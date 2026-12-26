use super::{
    should_use_bulk_fts5_rebuild_for_delete, should_use_bulk_fts5_rebuild_for_replace,
    SchemaMigration, SCHEMA_VERSION,
};
use crate::db::Database;
use crate::models::SyncExecutionStats;
use rusqlite::{params, Connection};
use tempfile::TempDir;

#[test]
fn test_run_migrations_rejects_negative_and_future_user_version() {
    let mut conn = Connection::open_in_memory().unwrap();
    conn.execute_batch("PRAGMA user_version = -1;").unwrap();
    let neg_err =
        Database::migrate_on_conn(&mut conn).expect_err("negative user_version must fail closed");
    assert!(neg_err.to_string().contains("invalid"));

    let future_ver = SCHEMA_VERSION + 5;
    conn.execute_batch(&format!("PRAGMA user_version = {};", future_ver))
        .unwrap();
    let future_err =
        Database::migrate_on_conn(&mut conn).expect_err("future user_version must fail closed");
    assert!(future_err.to_string().contains("newer than this StrmFlow"));
}

#[test]
fn test_run_migrations_rolls_back_failed_step_without_advancing_version() {
    fn step_ok(tx: &rusqlite::Transaction<'_>) -> anyhow::Result<()> {
        tx.execute_batch("CREATE TABLE mig_probe (id INTEGER PRIMARY KEY);")?;
        Ok(())
    }

    fn step_fail(tx: &rusqlite::Transaction<'_>) -> anyhow::Result<()> {
        tx.execute("INSERT INTO mig_probe (id) VALUES (1)", [])?;
        anyhow::bail!("simulated migration step failure")
    }

    let mut conn = Connection::open_in_memory().unwrap();
    let steps = [
        SchemaMigration {
            version: 1,
            apply: step_ok,
        },
        SchemaMigration {
            version: 2,
            apply: step_fail,
        },
    ];

    let err = Database::run_migrations(&mut conn, &steps)
        .expect_err("failing migration step must return an error");
    assert!(err.to_string().contains("simulated migration step failure"));

    let ver: i32 = conn
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(ver, 1, "user_version must remain at last committed step");

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM mig_probe", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 0, "failed step writes must roll back atomically");
}

#[test]
fn test_backfill_media_activity_skips_corrupt_and_dry_run_and_caps_at_600() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("schema_backfill.db");
    let mut conn = Connection::open(&db_path).unwrap();
    Database::apply_base_schema_ddl(&conn).unwrap();

    // Seed malformed row, dry_run row, and 610 valid actions to verify cap and resilience.
    conn.execute(
        "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
        params!["2026-06-01T00:00:00Z", "t1", "{corrupt-json"],
    )
    .unwrap();

    let dry = SyncExecutionStats {
        task_id: "t1".into(),
        task_name: "Task 1".into(),
        dry_run: true,
        sample_actions: vec!["[+STRM] /Shows/Dry/S01E01.strm".into()],
        ..Default::default()
    };
    conn.execute(
        "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
        params![
            "2026-06-01T00:01:00Z",
            "t1",
            serde_json::to_string(&dry).unwrap()
        ],
    )
    .unwrap();

    let mut actions = Vec::with_capacity(610);
    for i in 0..610 {
        actions.push(format!("[+STRM] /Shows/Series/S01E{:03}.strm", i));
    }
    let live = SyncExecutionStats {
        task_id: "t1".into(),
        task_name: "Task 1".into(),
        dry_run: false,
        sample_actions: actions,
        ..Default::default()
    };
    conn.execute(
        "INSERT INTO sync_history (created_at, task_id, json) VALUES (?1, ?2, ?3)",
        params![
            "2026-06-01T00:02:00Z",
            "t1",
            serde_json::to_string(&live).unwrap()
        ],
    )
    .unwrap();

    let tx = conn.transaction().unwrap();
    Database::backfill_media_activity(&tx).unwrap();
    tx.commit().unwrap();

    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count, 600, "backfill must cap retained rows at 600");

    // Re-running backfill when media_activity is non-empty must be a no-op.
    let tx2 = conn.transaction().unwrap();
    Database::backfill_media_activity(&tx2).unwrap();
    tx2.commit().unwrap();
    let count_after: i64 = conn
        .query_row("SELECT COUNT(*) FROM media_activity", [], |r| r.get(0))
        .unwrap();
    assert_eq!(count_after, 600);
}

#[test]
fn test_fts5_bulk_rebuild_thresholds_are_overflow_safe() {
    assert!(!should_use_bulk_fts5_rebuild_for_replace(100, 100, 200));
    assert!(should_use_bulk_fts5_rebuild_for_replace(256, 256, 512));
    assert!(should_use_bulk_fts5_rebuild_for_replace(
        usize::MAX,
        usize::MAX,
        usize::MAX
    ));

    assert!(!should_use_bulk_fts5_rebuild_for_delete(255, 255));
    assert!(should_use_bulk_fts5_rebuild_for_delete(256, 384));
    assert!(!should_use_bulk_fts5_rebuild_for_delete(256, 385));
    assert!(should_use_bulk_fts5_rebuild_for_delete(
        usize::MAX,
        usize::MAX
    ));
}

#[test]
fn test_run_migrations_rejects_non_positive_duplicate_and_out_of_order_versions() {
    fn noop_step(_tx: &rusqlite::Transaction<'_>) -> anyhow::Result<()> {
        Ok(())
    }

    let mut conn = Connection::open_in_memory().unwrap();
    let bad_sequences: &[&[SchemaMigration]] = &[
        &[SchemaMigration {
            version: 0,
            apply: noop_step,
        }],
        &[SchemaMigration {
            version: -2,
            apply: noop_step,
        }],
        &[
            SchemaMigration {
                version: 1,
                apply: noop_step,
            },
            SchemaMigration {
                version: 1,
                apply: noop_step,
            },
        ],
        &[
            SchemaMigration {
                version: 2,
                apply: noop_step,
            },
            SchemaMigration {
                version: 1,
                apply: noop_step,
            },
        ],
    ];

    for steps in bad_sequences {
        let err = Database::run_migrations(&mut conn, steps)
            .expect_err("invalid migration version sequence must fail closed");
        assert!(err.to_string().contains("Invalid migration sequence"));
        let ver: i32 = conn
            .query_row("PRAGMA user_version", [], |r| r.get(0))
            .unwrap();
        assert_eq!(
            ver, 0,
            "user_version must stay unchanged on rejected sequence"
        );
    }
}
