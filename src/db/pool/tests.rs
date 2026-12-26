use super::{open_reader_connections, open_writer_connection, ReaderPool, READER_POOL_SIZE};
use crate::db::Database;
use rusqlite::Connection;
use std::sync::{mpsc, Arc};
use std::time::Duration;
use tempfile::TempDir;

#[test]
fn test_open_writer_and_reader_connections_apply_expected_pragmas() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("pool_pragmas.db");

    let writer = open_writer_connection(&db_path).unwrap();
    let journal_mode: String = writer
        .query_row("PRAGMA journal_mode", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");

    let foreign_keys: i64 = writer
        .query_row("PRAGMA foreign_keys", [], |r| r.get(0))
        .unwrap();
    assert_eq!(foreign_keys, 1);

    let recursive_triggers: i64 = writer
        .query_row("PRAGMA recursive_triggers", [], |r| r.get(0))
        .unwrap();
    assert_eq!(recursive_triggers, 1);

    let synchronous: i64 = writer
        .query_row("PRAGMA synchronous", [], |r| r.get(0))
        .unwrap();
    assert_eq!(synchronous, 2);

    let journal_size_limit: i64 = writer
        .query_row("PRAGMA journal_size_limit", [], |r| r.get(0))
        .unwrap();
    assert_eq!(journal_size_limit, 67_108_864);

    let busy_timeout: i64 = writer
        .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
        .unwrap();
    assert_eq!(busy_timeout, 5000);

    writer
        .execute_batch("CREATE TABLE probe (id INTEGER PRIMARY KEY, val TEXT);")
        .unwrap();

    let readers = open_reader_connections(&db_path, 2).unwrap();
    assert_eq!(readers.len(), 2);
    for reader in &readers {
        let query_only: i64 = reader
            .query_row("PRAGMA query_only", [], |r| r.get(0))
            .unwrap();
        assert_eq!(query_only, 1);

        let reader_busy: i64 = reader
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        assert_eq!(reader_busy, 5000);

        let write_err = reader
            .execute("INSERT INTO probe (id, val) VALUES (1, 'deny')", [])
            .expect_err("read-only reader connection must reject writes");
        assert!(
            !write_err.to_string().is_empty(),
            "expected SQLite read-only error"
        );
    }
}

#[test]
fn test_open_writer_and_reader_connections_return_contextual_errors() {
    let tmp = TempDir::new().unwrap();
    let missing_dir_db = tmp.path().join("nonexistent_dir").join("fail.db");
    let writer_err = open_writer_connection(&missing_dir_db)
        .expect_err("opening writer in missing parent directory must fail");
    assert!(writer_err
        .to_string()
        .contains("Failed to open SQLite DB at"));

    let missing_file_db = tmp.path().join("does_not_exist.db");
    let reader_err = open_reader_connections(&missing_file_db, 1)
        .expect_err("opening read-only connection on missing file must fail");
    assert!(reader_err
        .to_string()
        .contains("Failed to open read-only SQLite DB at"));
}

#[test]
#[should_panic(expected = "ReaderPool requires at least one connection")]
fn test_reader_pool_new_panics_when_empty() {
    let _ = ReaderPool::new(Vec::new());
}

#[test]
fn test_reader_pool_checkout_return_deref_and_contention() {
    let conn = Connection::open_in_memory().unwrap();
    let pool = Arc::new(ReaderPool::new(vec![conn]));
    assert_eq!(pool.open_connection_count(), 1);

    let (acquired_tx, acquired_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    let pool_holder = Arc::clone(&pool);
    let holder = std::thread::spawn(move || {
        let mut guard = pool_holder.acquire_with_metrics(true, true).unwrap();
        // Exercise both Deref and DerefMut on ReaderGuard.
        let val: i64 = guard.query_row("SELECT 42", [], |r| r.get(0)).unwrap();
        assert_eq!(val, 42);
        let tx = guard.transaction().unwrap();
        let tx_val: i64 = tx.query_row("SELECT 43", [], |r| r.get(0)).unwrap();
        assert_eq!(tx_val, 43);
        tx.finish().unwrap();
        assert_eq!(pool_holder.open_connection_count(), 1);
        acquired_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });

    acquired_rx.recv().unwrap();

    let pool_waiter = Arc::clone(&pool);
    let (waiter_done_tx, waiter_done_rx) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let guard = pool_waiter.acquire_with_metrics(false, false).unwrap();
        let val: i64 = guard.query_row("SELECT 7", [], |r| r.get(0)).unwrap();
        waiter_done_tx.send(val).unwrap();
    });

    release_tx.send(()).unwrap();
    holder.join().unwrap();
    assert_eq!(waiter_done_rx.recv().unwrap(), 7);
    waiter.join().unwrap();
    assert_eq!(pool.open_connection_count(), 1);
}

#[test]
fn test_reader_pool_close_and_drain_idle_active_timeout_and_waiter_wakeup() {
    // Idle pool closes immediately and rejects subsequent acquires.
    let idle_pool = ReaderPool::new(vec![
        Connection::open_in_memory().unwrap(),
        Connection::open_in_memory().unwrap(),
    ]);
    assert!(idle_pool.close_and_drain(Duration::from_secs(1)));
    assert_eq!(idle_pool.open_connection_count(), 0);
    let err = idle_pool
        .acquire_with_metrics(false, false)
        .err()
        .expect("closed reader pool must reject acquire");
    assert!(err.to_string().contains("SQLite reader pool closed"));

    // Pool with checked-out connection returns false on timeout, then drops connection on guard release.
    let pool = Arc::new(ReaderPool::new(vec![
        Connection::open_in_memory().unwrap(),
        Connection::open_in_memory().unwrap(),
    ]));
    let guard_a = pool.acquire_with_metrics(false, true).unwrap();
    assert_eq!(pool.open_connection_count(), 2);

    assert!(!pool.close_and_drain(Duration::from_millis(20)));
    assert_eq!(
        pool.open_connection_count(),
        1,
        "idle connection must be dropped immediately while checked-out connection remains open"
    );
    drop(guard_a);
    assert_eq!(
        pool.open_connection_count(),
        0,
        "dropping last checked-out guard after closing must drop the connection"
    );

    // Waiting acquirer wakes up with closed error when close_and_drain runs, and active holder finishes before timeout.
    let wake_pool = Arc::new(ReaderPool::new(vec![Connection::open_in_memory().unwrap()]));
    let (held_tx, held_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    let holder_pool = Arc::clone(&wake_pool);
    let holder = std::thread::spawn(move || {
        let _guard = holder_pool.acquire_with_metrics(false, false).unwrap();
        held_tx.send(()).unwrap();
        release_rx.recv().unwrap();
    });
    held_rx.recv().unwrap();

    let waiter_pool = Arc::clone(&wake_pool);
    let (waiter_err_tx, waiter_err_rx) = mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let err = waiter_pool
            .acquire_with_metrics(false, false)
            .err()
            .expect("waiting acquirer must fail once pool closes");
        waiter_err_tx.send(err.to_string()).unwrap();
    });

    let closer_pool = Arc::clone(&wake_pool);
    let closer = std::thread::spawn(move || closer_pool.close_and_drain(Duration::from_secs(2)));

    let err_msg = waiter_err_rx.recv().unwrap();
    assert!(err_msg.contains("SQLite reader pool closed"));

    release_tx.send(()).unwrap();
    holder.join().unwrap();
    waiter.join().unwrap();
    assert!(closer.join().unwrap());
    assert_eq!(wake_pool.open_connection_count(), 0);
}

#[tokio::test]
async fn test_database_drain_and_close_readers_idle_idempotent_and_timeout_recovery() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drain_idle.db")).unwrap();
    assert_eq!(db.open_reader_connections(), READER_POOL_SIZE);

    assert!(db.drain_and_close_readers(Duration::from_secs(1)).await);
    assert_eq!(db.open_reader_connections(), 0);
    assert!(
        db.drain_and_close_readers(Duration::from_secs(1)).await,
        "drain_and_close_readers must be idempotent"
    );

    let read_err = db
        .run_blocking(|bdb| bdb.get_kv("config"))
        .await
        .expect_err("run_blocking must fail after reader semaphore is closed");
    assert!(read_err.to_string().contains("closed"));

    // Active async reader holding past timeout causes false return, then recovers once released.
    let db_busy = Database::open(&tmp.path().join("drain_busy.db")).unwrap();
    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let db_reader = db_busy.clone();
    let reader_task = tokio::spawn(async move {
        db_reader
            .run_blocking(move |bdb| {
                let _conn = bdb.read_conn()?;
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
    });

    entered_rx.await.unwrap();
    assert!(
        !db_busy
            .drain_and_close_readers(Duration::from_millis(25))
            .await
    );
    assert_eq!(db_busy.open_reader_connections(), 1);

    release_tx.send(()).unwrap();
    reader_task.await.unwrap().unwrap();
    assert!(
        db_busy
            .drain_and_close_readers(Duration::from_secs(1))
            .await
    );
    assert_eq!(db_busy.open_reader_connections(), 0);
}

#[tokio::test]
async fn test_blocking_read_conn_sources_and_with_immediate_tx_commit_rollback() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("tx_sources.db")).unwrap();

    // Exercise WriterConn read_conn path (both Deref and DerefMut) inside run_blocking_write.
    db.run_blocking_write(|wdb| {
        let mut conn = wdb.read_conn()?;
        let val: i64 = conn.query_row("SELECT 1", [], |r| r.get(0))?;
        assert_eq!(val, 1);
        let tx = conn.transaction()?;
        let tx_val: i64 = tx.query_row("SELECT 11", [], |r| r.get(0))?;
        assert_eq!(tx_val, 11);
        tx.finish()?;
        Ok(())
    })
    .await
    .unwrap();

    // Exercise ReaderPool read_conn path (both Deref and DerefMut) inside run_blocking.
    let reader_val = db
        .run_blocking(|rdb| {
            let mut conn = rdb.read_conn()?;
            let tx = conn.transaction()?;
            let val: i64 = tx.query_row("SELECT 2", [], |r| r.get(0))?;
            tx.finish()?;
            Ok(val)
        })
        .await
        .unwrap();
    assert_eq!(reader_val, 2);

    // Exercise with_immediate_tx commit and rollback semantics.
    let bdb = db.blocking();
    let committed: i64 = bdb
        .with_immediate_tx(|tx| {
            tx.execute(
                "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('pool_tx_key', 'committed')",
                [],
            )?;
            Ok(99)
        })
        .unwrap();
    assert_eq!(committed, 99);
    assert_eq!(
        bdb.get_kv("pool_tx_key").unwrap().as_deref(),
        Some("committed")
    );

    let err: anyhow::Result<()> = bdb.with_immediate_tx(|tx| {
        tx.execute(
            "INSERT OR REPLACE INTO app_kv (key, val) VALUES ('pool_tx_key', 'rolled_back')",
            [],
        )?;
        anyhow::bail!("simulated immediate tx failure")
    });
    assert!(err.is_err());
    assert_eq!(
        bdb.get_kv("pool_tx_key").unwrap().as_deref(),
        Some("committed")
    );
}

#[tokio::test]
async fn test_drain_and_close_readers_handles_duration_max_without_overflow() {
    let idle_pool = ReaderPool::new(vec![Connection::open_in_memory().unwrap()]);
    assert!(idle_pool.close_and_drain(Duration::MAX));
    assert_eq!(idle_pool.open_connection_count(), 0);

    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drain_max_dur.db")).unwrap();
    assert!(db.drain_and_close_readers(Duration::MAX).await);
    assert_eq!(db.open_reader_connections(), 0);
}

#[test]
fn test_reader_pool_close_and_drain_waits_for_last_guard_drop_before_zero_open_count() {
    let pool = Arc::new(ReaderPool::new(vec![Connection::open_in_memory().unwrap()]));
    let (acquired_tx, acquired_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();

    let holder_pool = Arc::clone(&pool);
    let holder = std::thread::spawn(move || {
        let guard = holder_pool.acquire_with_metrics(false, true).unwrap();
        acquired_tx.send(()).unwrap();
        release_rx.recv().unwrap();
        drop(guard);
    });
    acquired_rx.recv().unwrap();

    let closer_pool = Arc::clone(&pool);
    let closer = std::thread::spawn(move || closer_pool.close_and_drain(Duration::from_secs(2)));

    // Release the last reader guard after initiating shutdown drain.
    release_tx.send(()).unwrap();
    holder.join().unwrap();
    assert!(closer.join().unwrap());
    assert_eq!(pool.open_connection_count(), 0);
}
