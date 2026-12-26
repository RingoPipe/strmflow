use super::{list_fts5_triggers, LEGACY_GD_NODES_TABLE_SQL};
use crate::db::schema::*;
use crate::db::test_helpers::*;
use crate::db::*;
use tempfile::TempDir;

#[test]
fn test_fts5_rebuild_failure_rolls_back_and_drops_stale_triggers() {
    let tmp = TempDir::new().unwrap();

    // Case A: rebuild fails on a database without pre-existing FTS5 triggers.
    let fresh_fail_path = tmp.path().join("fts5_rebuild_fail_fresh.db");
    {
        let raw = Connection::open(&fresh_fail_path).unwrap();
        raw.execute_batch(LEGACY_GD_NODES_TABLE_SQL).unwrap();
        raw.execute_batch(
            "INSERT INTO gd_nodes VALUES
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
        raw.execute_batch(LEGACY_GD_NODES_TABLE_SQL).unwrap();
        raw.execute_batch(
            "INSERT INTO gd_nodes VALUES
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
fn test_fts5_recovery_rebuilds_stale_docs_when_gd_nodes_is_empty() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fts5_stale_empty_nodes.db");

    {
        let db = Database::open(&db_path).unwrap().blocking();
        let drive = sample_drive("drv_empty_rec", "EmptyRecDrive");
        db.upsert_drive(&drive).unwrap();
        db.upsert_node(&sample_node(
            "n_stale",
            "drv_empty_rec",
            "drv_empty_rec",
            "StaleGhost.mkv",
            false,
        ))
        .unwrap();

        // Drop triggers and wipe gd_nodes while leaving stale docs in gd_nodes_fts + dirty flag.
        let conn = db.inner.writer.lock();
        conn.execute_batch(DROP_GD_NODES_FTS5_TRIGGERS_SQL).unwrap();
        conn.execute("DELETE FROM gd_nodes", []).unwrap();
        conn.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES (?1, '1')",
            rusqlite::params![GD_NODES_FTS5_DIRTY_KV_KEY],
        )
        .unwrap();
        let stale_docs: i64 = conn
            .query_row("SELECT COUNT(*) FROM gd_nodes_fts_docsize", [], |r| {
                r.get(0)
            })
            .unwrap();
        assert!(
            stale_docs > 0,
            "FTS5 index should still contain stale docs before recovery"
        );
    }

    let recovered = Database::open(&db_path).unwrap().blocking();
    assert!(recovered.inner.fts5_trigram_enabled);
    assert_fts5_triggers_present(&recovered);
    assert_fts5_integrity(&recovered);

    let conn = recovered.inner.writer.lock();
    let docs_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM gd_nodes_fts_docsize", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(
        docs_after, 0,
        "stale FTS5 docs must be cleared when gd_nodes is empty"
    );
    let dirty_exists: i64 = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM app_kv WHERE key = ?1)",
            rusqlite::params![GD_NODES_FTS5_DIRTY_KV_KEY],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(dirty_exists, 0);
}

#[test]
fn test_fts5_recovery_rebuilds_when_ai_or_ad_trigger_missing_and_when_index_empty() {
    let tmp = TempDir::new().unwrap();

    // Missing gd_nodes_fts_ai with unindexed insert must trigger rebuild on reopen.
    let ai_path = tmp.path().join("fts5_missing_ai.db");
    {
        let db = Database::open(&ai_path).unwrap().blocking();
        let drive = sample_drive("drv_ai", "AiDrive");
        db.upsert_drive(&drive).unwrap();
        let conn = db.inner.writer.lock();
        conn.execute_batch("DROP TRIGGER gd_nodes_fts_ai;").unwrap();
        conn.execute(
            "INSERT INTO gd_nodes (id, drive_id, parent_id, name, mime_type, is_dir, size, md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed)
             VALUES ('n_ai', 'drv_ai', 'drv_ai', 'InsertedWithoutAiTrigger.mkv', 'video/x-matroska', 0, 1024, '', 0, '', '', 0)",
            [],
        )
        .unwrap();
    }
    let db_ai = Database::open(&ai_path).unwrap().blocking();
    assert!(db_ai.inner.fts5_trigram_enabled);
    assert_fts5_triggers_present(&db_ai);
    assert_fts5_integrity(&db_ai);
    assert_eq!(
        db_ai
            .search_drive_nodes("drv_ai", "InsertedWithoutAiTrigger", "all", 10)
            .unwrap()
            .len(),
        1
    );

    // Missing gd_nodes_fts_ad with orphaned FTS5 entry after delete must trigger rebuild on reopen.
    let ad_path = tmp.path().join("fts5_missing_ad.db");
    {
        let db = Database::open(&ad_path).unwrap().blocking();
        let drive = sample_drive("drv_ad", "AdDrive");
        db.upsert_drive(&drive).unwrap();
        db.upsert_node(&sample_node(
            "n_ad",
            "drv_ad",
            "drv_ad",
            "DeletedWithoutAdTrigger.mkv",
            false,
        ))
        .unwrap();
        let conn = db.inner.writer.lock();
        conn.execute_batch("DROP TRIGGER gd_nodes_fts_ad;").unwrap();
        conn.execute("DELETE FROM gd_nodes WHERE id = 'n_ad'", [])
            .unwrap();
    }
    let db_ad = Database::open(&ad_path).unwrap().blocking();
    assert!(db_ad.inner.fts5_trigram_enabled);
    assert_fts5_triggers_present(&db_ad);
    assert_fts5_integrity(&db_ad);
    assert!(db_ad
        .search_drive_nodes("drv_ad", "DeletedWithoutAdTrigger", "all", 10)
        .unwrap()
        .is_empty());

    // Empty FTS5 index while all three triggers and gd_nodes rows exist must trigger rebuild on reopen.
    let empty_fts_path = tmp.path().join("fts5_empty_with_rows.db");
    {
        let db = Database::open(&empty_fts_path).unwrap().blocking();
        let drive = sample_drive("drv_ef", "EmptyFtsDrive");
        db.upsert_drive(&drive).unwrap();
        db.upsert_node(&sample_node(
            "n_ef",
            "drv_ef",
            "drv_ef",
            "NeedsRebuildFromEmptyFts.mkv",
            false,
        ))
        .unwrap();
        let conn = db.inner.writer.lock();
        conn.execute(
            "INSERT INTO gd_nodes_fts(gd_nodes_fts) VALUES('delete-all')",
            [],
        )
        .unwrap();
    }
    let db_ef = Database::open(&empty_fts_path).unwrap().blocking();
    assert!(db_ef.inner.fts5_trigram_enabled);
    assert_fts5_triggers_present(&db_ef);
    assert_fts5_integrity(&db_ef);
    assert_eq!(
        db_ef
            .search_drive_nodes("drv_ef", "NeedsRebuildFromEmptyFts", "all", 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn test_fts5_corrupt_shadow_table_falls_back_to_like_search_cleanly() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("fts5_corrupt_shadow.db");

    {
        let db = Database::open(&db_path).unwrap().blocking();
        let drive = sample_drive("drv_corrupt_fts", "CorruptFtsDrive");
        db.upsert_drive(&drive).unwrap();
        db.upsert_node(&sample_node(
            "n_c1",
            "drv_corrupt_fts",
            "drv_corrupt_fts",
            "ShadowCorruptTarget.mkv",
            false,
        ))
        .unwrap();

        // Corrupt FTS5 by deleting its shadow rows while marking dirty so rebuild runs and fails
        // when gd_nodes_fts_config is tampered with.
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "DELETE FROM gd_nodes_fts_config;
             INSERT INTO gd_nodes_fts_config (k, v) VALUES ('version', 999999);
             INSERT OR REPLACE INTO app_kv (key, val) VALUES ('gd_nodes_fts5_dirty', '1');",
        )
        .unwrap();
    }

    let db = Database::open(&db_path).unwrap().blocking();
    assert!(
        !db.inner.fts5_trigram_enabled,
        "corrupt FTS5 shadow metadata must fall back to LIKE search"
    );
    {
        let conn = db.inner.writer.lock();
        assert!(
            list_fts5_triggers(&conn).is_empty(),
            "corrupt FTS5 fallback must drop all FTS5 triggers"
        );
    }
    let hits = db
        .search_drive_nodes("drv_corrupt_fts", "ShadowCorruptTarget", "video", 10)
        .unwrap();
    assert_eq!(hits.len(), 1);
    assert_eq!(hits[0].0.id, "n_c1");
}
