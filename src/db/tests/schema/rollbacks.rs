use super::{gd_drives_columns, read_user_version};
use crate::db::schema::*;
use crate::db::test_helpers::*;
use crate::db::*;
use tempfile::TempDir;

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
fn test_multi_step_migration_failure_commits_prior_steps_and_rolls_back_failing_step() {
    let mut conn = Connection::open_in_memory().unwrap();
    assert_eq!(read_user_version(&conn), 0);

    let migrations = [
        SchemaMigration {
            version: 1,
            apply: |tx| {
                tx.execute_batch("CREATE TABLE step1_ok (id INTEGER PRIMARY KEY);")?;
                Ok(())
            },
        },
        SchemaMigration {
            version: 2,
            apply: |tx| {
                tx.execute_batch("CREATE TABLE step2_partial (id INTEGER PRIMARY KEY);")?;
                tx.execute_batch("THIS IS INVALID SQL TO FORCE ROLLBACK;")?;
                Ok(())
            },
        },
        SchemaMigration {
            version: 3,
            apply: |tx| {
                tx.execute_batch("CREATE TABLE step3_unreachable (id INTEGER PRIMARY KEY);")?;
                Ok(())
            },
        },
    ];

    let err = Database::run_migrations(&mut conn, &migrations)
        .expect_err("step 2 SQL failure must abort migration run");
    assert!(!err.to_string().is_empty());
    assert_eq!(
        read_user_version(&conn),
        1,
        "user_version must stay at last committed migration step"
    );

    let table_exists = |name: &str| -> bool {
        conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
            rusqlite::params![name],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
            != 0
    };
    assert!(
        table_exists("step1_ok"),
        "committed step 1 table must remain"
    );
    assert!(
        !table_exists("step2_partial"),
        "rolled-back step 2 partial table must not persist"
    );
    assert!(
        !table_exists("step3_unreachable"),
        "step 3 must not execute after step 2 failure"
    );
}

#[test]
fn test_end_to_end_migration_v5_to_v6_failure_rolls_back_and_recovers() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("migration_v5_v6_rollback.db");

    // Seed a valid database rolled back to v5, then create a conflicting view named
    // cross_drive_move_stash so v6 index creation fails mid-migration.
    {
        let db = Database::open(&db_path).unwrap().blocking();
        let conn = db.inner.writer.lock();
        conn.execute_batch(
            "DROP TABLE IF EXISTS cross_drive_move_stash;
             CREATE VIEW cross_drive_move_stash AS SELECT 1 AS id;
             PRAGMA user_version = 5;",
        )
        .unwrap();
        assert_eq!(read_user_version(&conn), 5);
    }

    assert!(
        Database::open(&db_path).is_err(),
        "v6 migration must fail when cross_drive_move_stash is a conflicting view"
    );

    {
        let raw = Connection::open(&db_path).unwrap();
        assert_eq!(
            read_user_version(&raw),
            5,
            "failed v6 migration must keep user_version at 5"
        );
        let idx_count: i64 = raw
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master
                 WHERE type = 'index' AND name LIKE 'idx_move_stash_%'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            idx_count, 0,
            "rolled-back v6 migration must leave no partial move-stash indexes"
        );
        raw.execute_batch("DROP VIEW cross_drive_move_stash;")
            .unwrap();
    }

    // After removing the conflicting view, reopening upgrades cleanly to SCHEMA_VERSION.
    let recovered = Database::open(&db_path).unwrap().blocking();
    let conn = recovered.inner.writer.lock();
    assert_eq!(read_user_version(&conn), SCHEMA_VERSION);
    let idx_count: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND name LIKE 'idx_move_stash_%'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(idx_count, 3);
}
