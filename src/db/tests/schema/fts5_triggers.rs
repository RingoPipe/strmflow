use super::LEGACY_GD_NODES_TABLE_SQL;
use crate::db::test_helpers::*;
use crate::db::*;
use tempfile::TempDir;

#[test]
fn test_fts5_triggers_consistency_across_mutations_and_backfill() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fts5_triggers.db");

    // Simulate pre-existing DB without gd_nodes_fts to test one-time backfill on open.
    {
        let raw = Connection::open(&db_path).unwrap();
        raw.execute_batch(LEGACY_GD_NODES_TABLE_SQL).unwrap();
        raw.execute_batch(
            "INSERT INTO gd_nodes VALUES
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

    // Verify replace_drive_tree updates FTS5 entries.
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

    // Verify upsert_node (insert new + replace existing with renamed title).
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

    // Verify update_node_name updates FTS5 entries.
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

    // Verify delete_single_node removes FTS5 entry.
    db.delete_single_node("f2").unwrap();
    assert!(db
        .search_drive_nodes("drv1", "BetaEpisode", "all", 10)
        .unwrap()
        .is_empty());
    assert_fts5_integrity(&db);

    // Verify delete_node_subtree removes descendant FTS5 entries.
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

    // Verify commit_incremental_batch (upserts + subtree delete + single delete in one tx).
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
