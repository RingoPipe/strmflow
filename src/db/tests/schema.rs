use crate::db::schema::*;
use crate::db::test_helpers::*;
use crate::db::*;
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
        &crate::db::IncrementalCommitSideEffects::default(),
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

#[test]
fn test_gd_nodes_upserts_preserve_rowid_and_skip_fts5_rewrites_on_unchanged_name() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("fts5_upsert_counts.db"))
        .unwrap()
        .blocking();
    assert!(db.inner.fts5_trigram_enabled);

    let mut drive = sample_drive("drv_cnt", "CountDrive");
    db.upsert_drive(&drive).unwrap();
    let mut node = sample_node("n1", "drv_cnt", "drv_cnt", "StableTitle.mkv", false);
    db.upsert_node(&node).unwrap();

    let (root_rowid_before, node_rowid_before): (i64, i64) = {
        let conn = db.inner.writer.lock();
        let root_rid: i64 = conn
            .query_row("SELECT rowid FROM gd_nodes WHERE id = 'drv_cnt'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let node_rid: i64 = conn
            .query_row("SELECT rowid FROM gd_nodes WHERE id = 'n1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        conn.execute_batch(
            "CREATE TABLE test_fts_trigger_counts (event TEXT PRIMARY KEY, cnt INTEGER NOT NULL);
             INSERT INTO test_fts_trigger_counts VALUES ('ai', 0), ('ad', 0), ('au', 0);

             CREATE TRIGGER test_count_gd_nodes_ai AFTER INSERT ON gd_nodes BEGIN
                 UPDATE test_fts_trigger_counts SET cnt = cnt + 1 WHERE event = 'ai';
             END;
             CREATE TRIGGER test_count_gd_nodes_ad AFTER DELETE ON gd_nodes BEGIN
                 UPDATE test_fts_trigger_counts SET cnt = cnt + 1 WHERE event = 'ad';
             END;
             CREATE TRIGGER test_count_gd_nodes_au AFTER UPDATE OF name ON gd_nodes
             WHEN old.name != new.name BEGIN
                 UPDATE test_fts_trigger_counts SET cnt = cnt + 1 WHERE event = 'au';
             END;",
        )
        .unwrap();
        (root_rid, node_rid)
    };

    let read_counts = || -> (i64, i64, i64) {
        let conn = db.inner.writer.lock();
        let ai: i64 = conn
            .query_row(
                "SELECT cnt FROM test_fts_trigger_counts WHERE event = 'ai'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let ad: i64 = conn
            .query_row(
                "SELECT cnt FROM test_fts_trigger_counts WHERE event = 'ad'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        let au: i64 = conn
            .query_row(
                "SELECT cnt FROM test_fts_trigger_counts WHERE event = 'au'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        (ai, ad, au)
    };

    // Unchanged-name updates across upsert_node, commit_incremental_batch,
    // record_self_uploads_and_upsert_nodes, and upsert_drive must not fire ai/ad/au.
    node.size = 4096;
    db.upsert_node(&node).unwrap();

    node.modified_time = 2_000;
    db.commit_incremental_batch(
        "drv_cnt",
        std::slice::from_ref(&node),
        &[],
        &[],
        Some("t2"),
        &crate::db::IncrementalCommitSideEffects::default(),
    )
    .unwrap();

    node.md5_checksum = "md5_updated".to_string();
    db.record_self_uploads_and_upsert_nodes(std::slice::from_ref(&node))
        .unwrap();

    drive.start_page_token = "tok_updated".to_string();
    db.upsert_drive(&drive).unwrap();

    assert_eq!(
        read_counts(),
        (0, 0, 0),
        "unchanged-name upserts must not trigger INSERT, DELETE, or rename UPDATE FTS5 writes"
    );

    let (root_rowid_after, node_rowid_after): (i64, i64) = {
        let conn = db.inner.writer.lock();
        let root_rid: i64 = conn
            .query_row("SELECT rowid FROM gd_nodes WHERE id = 'drv_cnt'", [], |r| {
                r.get(0)
            })
            .unwrap();
        let node_rid: i64 = conn
            .query_row("SELECT rowid FROM gd_nodes WHERE id = 'n1'", [], |r| {
                r.get(0)
            })
            .unwrap();
        (root_rid, node_rid)
    };
    assert_eq!(root_rowid_before, root_rowid_after);
    assert_eq!(node_rowid_before, node_rowid_after);

    // Renaming via upsert_node must fire only the UPDATE trigger while keeping rowid stable.
    node.name = "RenamedTitle.mkv".to_string();
    db.upsert_node(&node).unwrap();
    assert_eq!(read_counts(), (0, 0, 1));
    let node_rowid_renamed: i64 = {
        let conn = db.inner.writer.lock();
        conn.query_row("SELECT rowid FROM gd_nodes WHERE id = 'n1'", [], |r| {
            r.get(0)
        })
        .unwrap()
    };
    assert_eq!(node_rowid_before, node_rowid_renamed);
    assert!(db
        .search_drive_nodes("drv_cnt", "StableTitle", "all", 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        db.search_drive_nodes("drv_cnt", "RenamedTitle", "all", 10)
            .unwrap()
            .len(),
        1
    );
    assert_fts5_integrity(&db);
}

#[test]
fn test_redundant_drive_parent_name_index_dropped_on_fresh_and_upgraded_dbs() {
    let tmp = TempDir::new().unwrap();

    let has_index = |db: &BlockingWriteDb, name: &str| -> bool {
        let conn = db.inner.writer.lock();
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = ?1)",
            rusqlite::params![name],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            != 0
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
            CREATE INDEX idx_nodes_drive_parent_name ON gd_nodes(drive_id, parent_id, name);",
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

fn read_user_version(conn: &Connection) -> i32 {
    conn.query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

fn gd_drives_columns(conn: &Connection) -> std::collections::HashSet<String> {
    let mut stmt = conn.prepare("PRAGMA table_info(gd_drives)").unwrap();
    stmt.query_map([], |r| r.get::<_, String>(1))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
}

fn list_fts5_triggers(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_master
             WHERE type = 'trigger' AND name LIKE 'gd_nodes_fts_%'
             ORDER BY name ASC",
        )
        .unwrap();
    stmt.query_map([], |r| r.get::<_, String>(0))
        .unwrap()
        .map(|r| r.unwrap())
        .collect()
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
    ];
    let expected_drive_cols = [
        "remark",
        "pool_id",
        "pull_concurrency_mode",
        "pull_concurrency",
        "pull_calibrated_at",
        "watch_account_id",
        "pull_stream_cap",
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
            let exists: i64 = conn
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
                    rusqlite::params![table],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(exists, 1, "fresh database missing table {}", table);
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
fn test_migration_alter_table_failure_rolls_back_and_preserves_user_version() {
    let tmp = TempDir::new().unwrap();

    // Multi-column ALTER TABLE failure must roll back earlier column additions in the same step.
    let partial_path = tmp.path().join("alter_partial_rollback.db");
    {
        let mut conn = Connection::open(&partial_path).unwrap();
        conn.execute_batch(
            "CREATE TABLE gd_drives (
                drive_id TEXT PRIMARY KEY,
                account_id TEXT NOT NULL,
                drive_name TEXT NOT NULL
            );
            INSERT INTO gd_drives (drive_id, account_id, drive_name)
                VALUES ('drv1', 'acc1', 'DriveOne');
            PRAGMA user_version = 1;",
        )
        .unwrap();

        let failing_migrations = [SchemaMigration {
            version: 2,
            apply: |tx| {
                Database::apply_gd_drives_column_migrations(
                    tx,
                    &[
                        (
                            "remark",
                            "ALTER TABLE gd_drives ADD COLUMN remark TEXT NOT NULL DEFAULT ''",
                        ),
                        // SQLite rejects NOT NULL without DEFAULT when rows already exist.
                        (
                            "pool_id",
                            "ALTER TABLE gd_drives ADD COLUMN pool_id TEXT NOT NULL",
                        ),
                    ],
                )
            },
        }];

        let err = Database::run_migrations(&mut conn, &failing_migrations);
        assert!(
            err.is_err(),
            "failing ALTER TABLE step must propagate SQLite error"
        );
        assert_eq!(
            read_user_version(&conn),
            1,
            "PRAGMA user_version must remain unchanged after rollback"
        );
        let cols = gd_drives_columns(&conn);
        assert!(
            !cols.contains("remark"),
            "earlier ALTER TABLE in failed transaction must be rolled back"
        );
        assert!(!cols.contains("pool_id"));
    }

    // End-to-end Database::open must fail and preserve user_version when ALTER TABLE fails on gd_drives.
    let broken_view_path = tmp.path().join("alter_broken_view.db");
    {
        let raw = Connection::open(&broken_view_path).unwrap();
        raw.execute_batch(
            "CREATE VIEW gd_drives AS SELECT 'drv1' AS drive_id;
            PRAGMA user_version = 1;",
        )
        .unwrap();
    }

    let open_res = Database::open(&broken_view_path);
    assert!(
        open_res.is_err(),
        "Database::open must surface ALTER TABLE errors instead of silently ignoring them"
    );
    {
        let raw = Connection::open(&broken_view_path).unwrap();
        assert_eq!(read_user_version(&raw), 1);
        assert!(!gd_drives_columns(&raw).contains("pull_stream_cap"));
    }
}

#[test]
fn test_media_activity_backfill_failure_rolls_back_and_preserves_user_version() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("backfill_rollback.db");

    {
        let db = Database::open(&db_path).unwrap();
        let conn = db.lock_writer_raw();
        conn.execute("DELETE FROM media_activity", []).unwrap();
        conn.execute("DELETE FROM sync_history", []).unwrap();

        let stats_ok = SyncExecutionStats {
            task_id: "t1".to_string(),
            task_name: "TaskOne".to_string(),
            mode: "incremental".to_string(),
            sample_actions: vec!["[+STRM] /Shows/AlphaShow/S01E01.mkv".to_string()],
            ..Default::default()
        };
        let stats_fail = SyncExecutionStats {
            task_id: "t2".to_string(),
            task_name: "TaskTwo".to_string(),
            mode: "incremental".to_string(),
            sample_actions: vec!["[+STRM] /Shows/BoomShow/S01E02.mkv".to_string()],
            ..Default::default()
        };
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-06-01T00:00:00Z",
                stats_ok.task_id,
                serde_json::to_string(&stats_ok).unwrap()
            ],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
            rusqlite::params![
                "2026-06-01T00:01:00Z",
                stats_fail.task_id,
                serde_json::to_string(&stats_fail).unwrap()
            ],
        )
        .unwrap();
        conn.execute_batch(
            "CREATE TRIGGER test_abort_media_backfill BEFORE INSERT ON media_activity
             WHEN new.task_id = 't2' BEGIN
                 SELECT RAISE(ABORT, 'injected media_activity backfill failure');
             END;
             PRAGMA user_version = 2;",
        )
        .unwrap();
    }

    let open_err = Database::open(&db_path);
    assert!(
        open_err.is_err(),
        "Database::open must surface media_activity backfill insert failures"
    );

    {
        let raw = Connection::open(&db_path).unwrap();
        assert_eq!(
            read_user_version(&raw),
            2,
            "PRAGMA user_version must stay at 2 when migration 3 rolls back"
        );
        let ma_count: i64 = raw
            .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            ma_count, 0,
            "first backfilled row must be rolled back when second row aborts"
        );
        raw.execute_batch("DROP TRIGGER test_abort_media_backfill;")
            .unwrap();
    }

    // Reopening after clearing the failure completes migration 3 atomically.
    let recovered = Database::open(&db_path).unwrap().blocking();
    {
        let conn = recovered.inner.writer.lock();
        assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
        let ma_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
            .unwrap();
        assert_eq!(ma_count, 2);
    }
}

#[test]
fn test_fts5_rebuild_failure_rolls_back_and_drops_stale_triggers() {
    let tmp = TempDir::new().unwrap();

    // Case A: rebuild fails on a database without pre-existing FTS5 triggers.
    let fresh_fail_path = tmp.path().join("fts5_rebuild_fail_fresh.db");
    {
        let raw = Connection::open(&fresh_fail_path).unwrap();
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
                ('drv1', 'drv1', '', 'FallbackDrive', 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0),
                ('f1', 'drv1', 'drv1', 'FallbackEpisode.mkv', 'video/x-matroska', 0, 1024, '', 0, '', '', 0);
            CREATE TABLE gd_nodes_fts (name TEXT);",
        )
        .unwrap();
    }

    let db_fresh = Database::open(&fresh_fail_path).unwrap().blocking();
    assert!(
        !db_fresh.inner.fts5_trigram_enabled,
        "failed FTS5 rebuild must disable trigram search and fall back to LIKE"
    );
    {
        let conn = db_fresh.inner.writer.lock();
        assert!(
            list_fts5_triggers(&conn).is_empty(),
            "failed FTS5 rebuild must leave zero gd_nodes_fts_* triggers installed"
        );
    }
    db_fresh
        .upsert_node(&sample_node(
            "f2",
            "drv1",
            "drv1",
            "AfterFallbackInsert.mkv",
            false,
        ))
        .unwrap();
    db_fresh
        .update_node_name("f2", "AfterFallbackRename.mkv")
        .unwrap();
    assert_eq!(
        db_fresh
            .search_drive_nodes("drv1", "AfterFallbackRename", "all", 10)
            .unwrap()
            .len(),
        1
    );
    db_fresh.delete_single_node("f2").unwrap();

    // Case B: rebuild fails on an existing database that already had gd_nodes_fts_* triggers.
    let stale_triggers_path = tmp.path().join("fts5_rebuild_fail_stale_triggers.db");
    {
        let raw = Connection::open(&stale_triggers_path).unwrap();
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
                ('drv2', 'drv2', '', 'StaleTriggerDrive', 'application/vnd.google-apps.folder', 1, 0, '', 0, '', '', 0),
                ('f1', 'drv2', 'drv2', 'ExistingMovie.mkv', 'video/x-matroska', 0, 2048, '', 0, '', '', 0);
            CREATE TABLE gd_nodes_fts (name TEXT);",
        )
        .unwrap();
        raw.execute_batch(GD_NODES_FTS5_TRIGGERS_SQL).unwrap();
        assert_eq!(list_fts5_triggers(&raw).len(), 3);
    }

    let db_stale = Database::open(&stale_triggers_path).unwrap().blocking();
    assert!(!db_stale.inner.fts5_trigram_enabled);
    {
        let conn = db_stale.inner.writer.lock();
        assert!(
            list_fts5_triggers(&conn).is_empty(),
            "fallback to LIKE search must atomically drop pre-existing gd_nodes_fts_* triggers"
        );
    }
    db_stale
        .upsert_node(&sample_node(
            "f2",
            "drv2",
            "drv2",
            "PostCleanupInsert.mkv",
            false,
        ))
        .unwrap();
    db_stale
        .update_node_name("f2", "PostCleanupRename.mkv")
        .unwrap();
    assert_eq!(
        db_stale
            .search_drive_nodes("drv2", "PostCleanupRename", "all", 10)
            .unwrap()
            .len(),
        1
    );
    db_stale.delete_single_node("f2").unwrap();
}

#[test]
fn test_multi_statement_write_helpers_roll_back_on_injected_failure() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("write_tx_rollbacks.db"))
        .unwrap()
        .blocking();

    // upsert_drive must roll back gd_drives when the root gd_nodes upsert fails.
    {
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "CREATE TRIGGER test_abort_upsert_drive_node BEFORE INSERT ON gd_nodes
             WHEN new.id = 'drv_tx_fail' BEGIN
                 SELECT RAISE(ABORT, 'injected upsert_drive failure');
             END;",
        )
        .unwrap();
    }
    let drive_err = db.upsert_drive(&sample_drive("drv_tx_fail", "RollbackDrive"));
    assert!(drive_err.is_err());
    assert!(
        db.get_drive("drv_tx_fail").unwrap().is_none(),
        "gd_drives row must be rolled back when root node insert fails"
    );
    {
        let conn = db.inner.writer.lock();
        conn.execute_batch("DROP TRIGGER test_abort_upsert_drive_node;")
            .unwrap();
    }

    // delete_workflow must roll back workflow_runs deletion when workflows deletion fails.
    let now = chrono::Utc::now();
    let wf = WorkflowDefinition {
        id: "wf_tx_fail".to_string(),
        name: "RollbackWorkflow".to_string(),
        description: String::new(),
        enabled: true,
        webhook_token: String::new(),
        nodes: vec![],
        edges: vec![],
        created_at: now,
        updated_at: now,
        last_run_at: None,
        last_status: String::new(),
    };
    db.upsert_workflow(&wf).unwrap();
    let wf_run = WorkflowRunRecord {
        id: "run_tx_keep".to_string(),
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        trigger_source: "manual".to_string(),
        status: "success".to_string(),
        started_at: now,
        duration_ms: 10,
        node_runs: vec![],
        summary: "ok".to_string(),
    };
    db.append_workflow_run(&wf_run).unwrap();
    {
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "CREATE TRIGGER test_abort_delete_workflow BEFORE DELETE ON workflows
             WHEN old.id = 'wf_tx_fail' BEGIN
                 SELECT RAISE(ABORT, 'injected delete_workflow failure');
             END;",
        )
        .unwrap();
    }
    assert!(db.delete_workflow(&wf.id).is_err());
    assert!(db.get_workflow(&wf.id).unwrap().is_some());
    assert_eq!(
        db.list_workflow_runs(&wf.id, 10).unwrap().len(),
        1,
        "workflow_runs deletion must roll back when workflow deletion fails"
    );
    {
        let conn = db.inner.writer.lock();
        conn.execute_batch("DROP TRIGGER test_abort_delete_workflow;")
            .unwrap();
    }

    // append_workflow_run must roll back the inserted run when retention trimming fails.
    {
        let conn = db.inner.writer.lock();
        let mut stmt = conn
            .prepare(
                "INSERT INTO workflow_runs (id, workflow_id, created_at, json)
                 VALUES (?1, ?2, ?3, ?4)",
            )
            .unwrap();
        let base_json = serde_json::to_string(&wf_run).unwrap();
        for idx in 0..300usize {
            let ts = (now - chrono::Duration::seconds(idx as i64 + 1)).to_rfc3339();
            stmt.execute(rusqlite::params![
                format!("seed_run_{:03}", idx),
                wf.id,
                ts,
                base_json
            ])
            .unwrap();
        }
        conn.execute_batch(
            "CREATE TRIGGER test_abort_trim_workflow_runs BEFORE DELETE ON workflow_runs
             BEGIN
                 SELECT RAISE(ABORT, 'injected append_workflow_run trim failure');
             END;",
        )
        .unwrap();
    }
    let failed_run = WorkflowRunRecord {
        id: "run_should_rollback".to_string(),
        workflow_id: wf.id.clone(),
        workflow_name: wf.name.clone(),
        trigger_source: "manual".to_string(),
        status: "success".to_string(),
        started_at: now + chrono::Duration::seconds(10),
        duration_ms: 5,
        node_runs: vec![],
        summary: "rollback".to_string(),
    };
    assert!(db.append_workflow_run(&failed_run).is_err());
    {
        let conn = db.inner.writer.lock();
        let inserted: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM workflow_runs WHERE id = 'run_should_rollback')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            inserted, 0,
            "workflow_runs insert must roll back when retention trim fails"
        );
        conn.execute_batch("DROP TRIGGER test_abort_trim_workflow_runs;")
            .unwrap();
    }

    // append_history must roll back the inserted history row when retention trimming fails.
    {
        let conn = db.inner.writer.lock();
        let mut stmt = conn
            .prepare("INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)")
            .unwrap();
        let seed_stats = SyncExecutionStats {
            task_id: "seed_task".to_string(),
            task_name: "SeedTask".to_string(),
            mode: "incremental".to_string(),
            ..Default::default()
        };
        let seed_json = serde_json::to_string(&seed_stats).unwrap();
        for _ in 0..500usize {
            stmt.execute(rusqlite::params![
                "2026-06-01T00:00:00Z",
                "seed_task",
                seed_json
            ])
            .unwrap();
        }
        conn.execute_batch(
            "CREATE TRIGGER test_abort_trim_sync_history BEFORE DELETE ON sync_history
             BEGIN
                 SELECT RAISE(ABORT, 'injected append_history trim failure');
             END;",
        )
        .unwrap();
    }
    let failed_stats = SyncExecutionStats {
        task_id: "history_should_rollback".to_string(),
        task_name: "RollbackHistory".to_string(),
        mode: "incremental".to_string(),
        ..Default::default()
    };
    assert!(db.append_history(&failed_stats).is_err());
    {
        let conn = db.inner.writer.lock();
        let inserted: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sync_history WHERE task_id = 'history_should_rollback')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            inserted, 0,
            "sync_history insert must roll back when retention trim fails"
        );
        let total: i64 = conn
            .query_row("SELECT COUNT(*) FROM sync_history", [], |r| r.get(0))
            .unwrap();
        assert_eq!(total, 500);
        conn.execute_batch("DROP TRIGGER test_abort_trim_sync_history;")
            .unwrap();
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
    let table_exists: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'task_delete_events')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(table_exists, 1);
    let index_exists: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'index' AND name = 'idx_task_delete_events_task_recorded')",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(index_exists, 1);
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
        let table_exists: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'ignored_oversized_meta')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(table_exists, 1);
    }

    upgraded
        .record_ignored_oversized_meta("task-v4", &[("poster.jpg".to_string(), 256 * 1024 * 1024)])
        .unwrap();
    let ignored = upgraded.list_ignored_oversized_meta("task-v4").unwrap();
    assert_eq!(ignored.get("poster.jpg"), Some(&(256 * 1024 * 1024)));
}

#[test]
fn test_fts5_fallback_recovery_rebuilds_index_and_clears_dirty_flag() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fts5_fallback_recovery.db");

    {
        let db = Database::open(&db_path).unwrap().blocking();
        assert!(db.inner.fts5_trigram_enabled);

        let drive = sample_drive("drv_rec", "RecoveryDrive");
        db.upsert_drive(&drive).unwrap();
        for node in [
            sample_node("n_alpha", "drv_rec", "drv_rec", "AlphaMovie.mkv", false),
            sample_node("n_beta", "drv_rec", "drv_rec", "BetaEpisode.mkv", false),
            sample_node("n_gamma", "drv_rec", "drv_rec", "GammaDeleteMe.mkv", false),
        ] {
            db.upsert_node(&node).unwrap();
        }
        assert_eq!(
            db.search_drive_nodes("drv_rec", "AlphaMovie", "all", 10)
                .unwrap()
                .len(),
            1
        );

        // Force init_gd_nodes_fts5 into its fallback failure branch by replacing gd_nodes_fts
        // with a plain table so the FTS5 rebuild command errors out.
        let mut conn = db.inner.writer.lock();
        conn.execute_batch(
            "DROP TABLE gd_nodes_fts;
             CREATE TABLE gd_nodes_fts (name TEXT);
             DROP TRIGGER IF EXISTS gd_nodes_fts_au;",
        )
        .unwrap();

        let enabled = Database::init_gd_nodes_fts5(&mut conn);
        assert!(
            !enabled,
            "corrupt/non-FTS5 gd_nodes_fts must trigger LIKE fallback"
        );

        let remaining_triggers: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'trigger'
                   AND name IN ('gd_nodes_fts_ai', 'gd_nodes_fts_ad', 'gd_nodes_fts_au')",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            remaining_triggers, 0,
            "fallback must drop all three FTS5 triggers"
        );

        let dirty_val: Option<String> = conn
            .query_row(
                "SELECT val FROM app_kv WHERE key = ?1",
                rusqlite::params![GD_NODES_FTS5_DIRTY_KV_KEY],
                |r| r.get(0),
            )
            .optional()
            .unwrap();
        assert_eq!(
            dirty_val.as_deref(),
            Some("1"),
            "fallback must record dirty state in app_kv"
        );

        // Restore an existing, non-empty FTS5 table holding pre-fallback rows, then mutate
        // gd_nodes while triggers are absent (simulating LIKE-fallback runtime mutations).
        conn.execute_batch(
            "DROP TABLE gd_nodes_fts;
             CREATE VIRTUAL TABLE gd_nodes_fts USING fts5(
                 name,
                 content='gd_nodes',
                 content_rowid='rowid',
                 tokenize='trigram'
             );
             INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('rebuild');",
        )
        .unwrap();
        conn.execute(
            "UPDATE gd_nodes SET name = 'AlphaRenamed.mkv' WHERE id = 'n_alpha'",
            [],
        )
        .unwrap();
        conn.execute("DELETE FROM gd_nodes WHERE id = 'n_gamma'", [])
            .unwrap();
        conn.execute(
            "INSERT INTO gd_nodes (id, drive_id, parent_id, name, mime_type, is_dir, size, md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed)
             VALUES ('n_delta', 'drv_rec', 'drv_rec', 'DeltaAdded.mkv', 'video/x-matroska', 0, 1024, '', 0, '', '', 0)",
            [],
        )
        .unwrap();
    }

    // Reopening runs init_gd_nodes_fts5 and must rebuild gd_nodes_fts despite fts_existed && fts_has_docs.
    let recovered = Database::open(&db_path).unwrap().blocking();
    assert!(recovered.inner.fts5_trigram_enabled);
    assert_fts5_triggers_present(&recovered);
    assert_fts5_integrity(&recovered);

    {
        let conn = recovered.inner.writer.lock();
        let dirty_exists: i64 = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM app_kv WHERE key = ?1)",
                rusqlite::params![GD_NODES_FTS5_DIRTY_KV_KEY],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            dirty_exists, 0,
            "dirty flag must be cleared inside recovery transaction"
        );
    }

    assert!(recovered
        .search_drive_nodes("drv_rec", "AlphaMovie", "all", 10)
        .unwrap()
        .is_empty());
    assert!(recovered
        .search_drive_nodes("drv_rec", "GammaDeleteMe", "all", 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        recovered
            .search_drive_nodes("drv_rec", "AlphaRenamed", "all", 10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        recovered
            .search_drive_nodes("drv_rec", "BetaEpisode", "all", 10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        recovered
            .search_drive_nodes("drv_rec", "DeltaAdded", "all", 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_fts5_recovery_rebuilds_when_trigger_missing_without_dirty_flag() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fts5_missing_trigger.db");

    {
        let db = Database::open(&db_path).unwrap().blocking();
        let drive = sample_drive("drv_mt", "MissingTriggerDrive");
        db.upsert_drive(&drive).unwrap();
        db.upsert_node(&sample_node(
            "n_1",
            "drv_mt",
            "drv_mt",
            "OriginalTitle.mkv",
            false,
        ))
        .unwrap();

        let conn = db.inner.writer.lock();
        conn.execute_batch("DROP TRIGGER gd_nodes_fts_au;").unwrap();
        conn.execute(
            "UPDATE gd_nodes SET name = 'UpdatedTitle.mkv' WHERE id = 'n_1'",
            [],
        )
        .unwrap();
    }

    let recovered = Database::open(&db_path).unwrap().blocking();
    assert!(recovered.inner.fts5_trigram_enabled);
    assert_fts5_triggers_present(&recovered);
    assert_fts5_integrity(&recovered);
    assert!(recovered
        .search_drive_nodes("drv_mt", "OriginalTitle", "all", 10)
        .unwrap()
        .is_empty());
    assert_eq!(
        recovered
            .search_drive_nodes("drv_mt", "UpdatedTitle", "all", 10)
            .unwrap()
            .len(),
        1
    );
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
