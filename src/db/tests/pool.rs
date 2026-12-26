use crate::db::test_helpers::*;
use crate::db::*;
use rusqlite::TransactionBehavior;
use std::time::Duration;
use tempfile::TempDir;

#[test]
fn test_reader_pool_reads_concurrently_during_open_write_transaction() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wal_concurrent.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv1", "MediaDrive");
    db.upsert_drive(&drive).unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            sample_node("dir1", "drv1", "drv1", "Movies", true),
            sample_node("file1", "drv1", "dir1", "film.mkv", false),
        ],
    )
    .unwrap();

    // Hold both the writer mutex and an active SQLite IMMEDIATE write transaction.
    let mut writer = db.inner.writer.lock();
    let tx = writer
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .unwrap();
    tx.execute(
        "INSERT INTO gd_nodes (
            id, drive_id, parent_id, name, mime_type, is_dir, size,
            md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
        ) VALUES ('file2', 'drv1', 'dir1', 'uncommitted.mkv', 'video/x-matroska', 0, 2048, '', 1000, '', '', 0)",
        [],
    )
    .unwrap();

    // Concurrent reader queries on another thread must succeed immediately without waiting on writer.
    let db_reader = db.clone();
    let handle = std::thread::spawn(move || {
        let drives = db_reader.list_drives().unwrap();
        let children = db_reader.browse_children("drv1", "dir1").unwrap();
        let all_nodes = db_reader.list_all_drive_nodes("drv1").unwrap();
        let cfg = db_reader.load_config().unwrap();
        (
            drives.len(),
            children.len(),
            all_nodes.len(),
            cfg.server.gd_webhook_path,
        )
    });

    let (drive_cnt, child_cnt, all_cnt, webhook_path) = handle.join().unwrap();
    assert_eq!(drive_cnt, 1);
    // WAL snapshot isolation: reader sees committed rows only (not uncommitted file2)
    assert_eq!(child_cnt, 1);
    assert_eq!(all_cnt, 3); // root + dir1 + file1
    assert!(!webhook_path.is_empty());

    tx.commit().unwrap();
    drop(writer);

    // Once committed, readers immediately see the new row.
    let children_after = db.browse_children("drv1", "dir1").unwrap();
    assert_eq!(children_after.len(), 2);
}

#[test]
fn test_reader_connections_enforce_query_only() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("readonly_check.db"))
        .unwrap()
        .blocking();
    let rconn = db.read_conn().unwrap();
    let res = rconn.execute(
        "INSERT INTO app_kv (key, val) VALUES ('should_fail', '1')",
        [],
    );
    assert!(
        res.is_err(),
        "read-only WAL reader connection must reject writes"
    );
}

#[tokio::test]
async fn test_run_blocking_offloads_and_propagates_results() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("blocking.db")).unwrap();
    let drive = sample_drive("drv_b", "BlockingDrive");
    db.upsert_drive(&drive).await.unwrap();

    let count = db
        .run_blocking(|db| Ok(db.list_drives()?.len()))
        .await
        .unwrap();
    assert_eq!(count, 1);

    let err: Result<()> = db.run_blocking(|_db| Err(anyhow::anyhow!("boom"))).await;
    assert!(err.is_err());
}

#[test]
fn test_sanitize_drive_segment_neutralizes_separators_traversal_and_controls() {
    // Rclone `/` compatibility preserved
    assert_eq!(
        Database::sanitize_drive_segment("A/B.mkv"),
        "A\u{FF0F}B.mkv"
    );
    // Backslash neutralized
    assert_eq!(
        Database::sanitize_drive_segment(r"..\canary.mkv"),
        "..\u{FF3C}canary.mkv"
    );
    assert_eq!(
        Database::sanitize_drive_segment("../canary.mkv"),
        "..\u{FF0F}canary.mkv"
    );
    // Reserved traversal segments neutralized
    assert_eq!(Database::sanitize_drive_segment(".."), "\u{FF0E}\u{FF0E}");
    assert_eq!(Database::sanitize_drive_segment("."), "\u{FF0E}");
    // NUL and control characters stripped
    assert_eq!(
        Database::sanitize_drive_segment("ep\0\n\r\t01.mkv"),
        "ep01.mkv"
    );
    assert_eq!(Database::sanitize_drive_segment("\0\n"), "_");
    assert_eq!(Database::sanitize_drive_segment(""), "_");
}

#[test]
fn test_health_check_and_checkpoint_wal() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db_path = tmp.path().join("wal_test.db");
    let db_handle = Database::open(&db_path).unwrap();
    let db = db_handle.blocking();

    // Healthy DB passes health_check.
    db.health_check()
        .expect("healthy DB must pass health_check");

    // Write data so WAL contains frames, then checkpoint with TRUNCATE.
    let mut cfg = db_handle.load_config().unwrap();
    cfg.server.debounce_seconds = 12;
    db.save_config(&cfg).unwrap();

    let (busy, _log_frames, _checkpointed) = db
        .checkpoint_wal()
        .expect("PRAGMA wal_checkpoint(TRUNCATE) should succeed");
    assert_eq!(busy, 0, "checkpoint should not be busy when idle");

    let wal_path = db_path.with_extension("db-wal");
    if wal_path.exists() {
        assert_eq!(
            std::fs::metadata(&wal_path).unwrap().len(),
            0,
            "WAL file should be truncated to 0 bytes after TRUNCATE checkpoint"
        );
    }

    // Dropping app_kv simulates schema/storage failure and causes health_check to fail.
    {
        let writer = db_handle.lock_writer_raw();
        writer.execute("DROP TABLE app_kv", []).unwrap();
    }
    assert!(
        db.health_check().is_err(),
        "health_check must return Err when SQLite query fails"
    );
}

#[test]
fn test_reader_pool_saturation_with_concurrent_writer() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("reader_saturation.db"))
        .unwrap()
        .blocking();
    let drive = sample_drive("drv_sat", "SatDrive");
    db.upsert_drive(&drive).unwrap();
    db.replace_drive_tree(
        &drive,
        &[
            sample_node("dir_sat", "drv_sat", "drv_sat", "Movies", true),
            sample_node("file_sat", "drv_sat", "dir_sat", "Item.mkv", false),
        ],
    )
    .unwrap();

    let reader_count = READER_POOL_SIZE * 3; // 18 > READER_POOL_SIZE (6)
    let barrier = Arc::new(std::sync::Barrier::new(reader_count + 1));

    let mut handles = Vec::with_capacity(reader_count + 1);
    for r_idx in 0..reader_count {
        let db_r = db.clone();
        let bar = barrier.clone();
        handles.push(std::thread::spawn(move || {
            bar.wait();
            for _ in 0..20 {
                let drv = db_r.get_drive("drv_sat").unwrap().unwrap();
                assert_eq!(drv.drive_id, "drv_sat");
                let children = db_r.browse_children("drv_sat", "dir_sat").unwrap();
                assert!(!children.is_empty());
                let _ = db_r.load_config().unwrap();
                if r_idx % 2 == 0 {
                    let _ = db_r.list_drives().unwrap();
                }
            }
        }));
    }

    // Concurrent active writer updating drive metadata and kv entries.
    let db_w = db.clone();
    let bar_w = barrier.clone();
    handles.push(std::thread::spawn(move || {
        bar_w.wait();
        for i in 0..20 {
            let mut d = sample_drive("drv_sat", "SatDrive");
            d.start_page_token = format!("tok_{}", i);
            db_w.upsert_drive(&d).unwrap();
            db_w.set_kv("reader_sat_marker", &format!("v{}", i))
                .unwrap();
        }
    }));

    for h in handles {
        h.join()
            .expect("reader/writer thread must complete cleanly without deadlock");
    }
    assert_eq!(
        db.get_kv("reader_sat_marker").unwrap().as_deref(),
        Some("v19")
    );
}

#[test]
fn test_reader_saturation_does_not_stall_two_worker_runtime() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let _ = crate::metrics::install_prometheus_recorder();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();

    rt.block_on(async {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("reader_sat_async.db")).unwrap();
        db.upsert_drive(&sample_drive("drv_async_sat", "AsyncSatDrive"))
            .await
            .unwrap();

        let entered = Arc::new(AtomicUsize::new(0));
        let mut release_txs = Vec::with_capacity(READER_POOL_SIZE);
        let mut held_handles = Vec::with_capacity(READER_POOL_SIZE);

        for _ in 0..READER_POOL_SIZE {
            let db_c = db.clone();
            let entered_c = Arc::clone(&entered);
            let (tx, rx) = std::sync::mpsc::channel::<()>();
            release_txs.push(tx);
            held_handles.push(tokio::spawn(async move {
                db_c.run_blocking(move |bdb| {
                    entered_c.fetch_add(1, Ordering::SeqCst);
                    let drives = bdb.list_drives()?;
                    assert_eq!(drives.len(), 1);
                    rx.recv().expect("release signal");
                    Ok(())
                })
                .await
            }));
        }

        // Wait for all 6 reader permits to be checked out inside spawn_blocking.
        let deadline = Instant::now() + Duration::from_secs(5);
        while entered.load(Ordering::SeqCst) < READER_POOL_SIZE {
            assert!(
                Instant::now() < deadline,
                "timed out waiting for all {} reader permits to be acquired",
                READER_POOL_SIZE
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        assert_eq!(db.reader_available_permits(), 0);

        // Queue additional async readers while all 6 reader permits are saturated.
        let mut queued_handles = Vec::new();
        for _ in 0..4 {
            let db_c = db.clone();
            queued_handles.push(tokio::spawn(async move { db_c.list_drives().await }));
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
        assert_eq!(db.reader_available_permits(), 0);

        // An unrelated async timer and spawned task on this 2-worker runtime must complete
        // without stalling behind saturated SQLite readers (held until after this block).
        let unrelated_val = tokio::time::timeout(Duration::from_secs(2), async {
            tokio::time::sleep(Duration::from_millis(30)).await;
            tokio::spawn(async { 40usize + 2usize }).await.unwrap()
        })
        .await
        .expect("unrelated async timer stalled on 2-worker runtime while readers were saturated");
        assert_eq!(unrelated_val, 42);

        // Release all held readers and verify every held and queued reader completes cleanly.
        for tx in release_txs {
            tx.send(()).unwrap();
        }
        for h in held_handles {
            h.await.unwrap().unwrap();
        }
        for h in queued_handles {
            let drives = h.await.unwrap().unwrap();
            assert_eq!(drives.len(), 1);
        }
        assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
    });
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_run_blocking_write_reads_on_writer_conn_without_touching_reader_pool() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let _ = crate::metrics::install_prometheus_recorder();
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("write_reads_own_conn.db")).unwrap();
    db.upsert_drive(&sample_drive("drv_initial", "InitialDrive"))
        .await
        .unwrap();

    let entered = Arc::new(AtomicUsize::new(0));
    let mut release_txs = Vec::with_capacity(READER_POOL_SIZE);
    let mut held_handles = Vec::with_capacity(READER_POOL_SIZE);

    // Hold all READER_POOL_SIZE reader permits AND all underlying ReaderPool connections.
    for _ in 0..READER_POOL_SIZE {
        let db_c = db.clone();
        let entered_c = Arc::clone(&entered);
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        release_txs.push(tx);
        held_handles.push(tokio::spawn(async move {
            db_c.run_blocking(move |bdb| {
                let _rconn = bdb.read_conn()?;
                entered_c.fetch_add(1, Ordering::SeqCst);
                rx.recv().expect("release signal");
                Ok(())
            })
            .await
        }));
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    while entered.load(Ordering::SeqCst) < READER_POOL_SIZE {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for all {} reader connections to be checked out",
            READER_POOL_SIZE
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(db.reader_available_permits(), 0);

    // While all ReaderPool connections are held, a run_blocking_write closure performing
    // mixed reads and writes must complete immediately on the owned writer connection
    // instead of parking on ReaderPool's condvar or inflating active readers.
    let write_result = tokio::time::timeout(
        Duration::from_secs(2),
        db.run_blocking_write(|wdb| {
            let before = wdb.list_drives()?;
            assert_eq!(before.len(), 1);
            wdb.upsert_drive(&sample_drive("drv_added", "AddedDrive"))?;
            let after = wdb.get_drive("drv_added")?;
            assert!(after.is_some());
            Ok(wdb.list_drives()?.len())
        }),
    )
    .await
    .expect("run_blocking_write must not park on ReaderPool when all readers are held")
    .unwrap();
    assert_eq!(write_result, 2);

    for tx in release_txs {
        tx.send(()).unwrap();
    }
    for h in held_handles {
        h.await.unwrap().unwrap();
    }
    assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_writer_contention_suspends_on_semaphore_without_extra_blocking_threads() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("writer_contend.db")).unwrap();

    let entered = Arc::new(AtomicBool::new(false));
    let in_flight = Arc::new(AtomicUsize::new(0));
    let max_in_flight = Arc::new(AtomicUsize::new(0));
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

    let db_w0 = db.clone();
    let entered_w0 = Arc::clone(&entered);
    let in_flight_w0 = Arc::clone(&in_flight);
    let max_w0 = Arc::clone(&max_in_flight);
    let writer0 = tokio::spawn(async move {
        db_w0
            .run_blocking_write(move |bdb| {
                let cur = in_flight_w0.fetch_add(1, Ordering::SeqCst) + 1;
                max_w0.fetch_max(cur, Ordering::SeqCst);
                entered_w0.store(true, Ordering::SeqCst);
                bdb.set_kv("writer_test_0", "held")?;
                release_rx.recv().expect("release writer0");
                in_flight_w0.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            })
            .await
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    while !entered.load(Ordering::SeqCst) {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for writer0 to enter"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(db.writer_available_permits(), 0);
    assert_eq!(in_flight.load(Ordering::SeqCst), 1);

    // Spawn 4 contending async writers; all must suspend on writer_sem without entering
    // spawn_blocking until writer0 finishes.
    let mut pending = Vec::new();
    for i in 1..=4usize {
        let db_c = db.clone();
        let in_flight_c = Arc::clone(&in_flight);
        let max_c = Arc::clone(&max_in_flight);
        pending.push(tokio::spawn(async move {
            db_c.run_blocking_write(move |bdb| {
                let cur = in_flight_c.fetch_add(1, Ordering::SeqCst) + 1;
                max_c.fetch_max(cur, Ordering::SeqCst);
                bdb.set_kv(&format!("writer_test_{}", i), "ok")?;
                in_flight_c.fetch_sub(1, Ordering::SeqCst);
                Ok(())
            })
            .await
        }));
    }

    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(db.writer_available_permits(), 0);
    assert_eq!(
        in_flight.load(Ordering::SeqCst),
        1,
        "pending writers must suspend on writer_sem without occupying extra spawn_blocking threads"
    );
    for h in &pending {
        assert!(
            !h.is_finished(),
            "pending writer should still be awaiting semaphore"
        );
    }

    // Release writer0 and verify all writers finish sequentially and persist their data.
    release_tx.send(()).unwrap();
    writer0.await.unwrap().unwrap();
    for h in pending {
        h.await.unwrap().unwrap();
    }

    assert_eq!(
        max_in_flight.load(Ordering::SeqCst),
        1,
        "at most one writer closure may occupy a spawn_blocking thread at a time"
    );
    assert_eq!(in_flight.load(Ordering::SeqCst), 0);
    assert_eq!(db.writer_available_permits(), 1);
    assert_eq!(
        db.get_kv("writer_test_0").await.unwrap().as_deref(),
        Some("held")
    );
    for i in 1..=4usize {
        assert_eq!(
            db.get_kv(&format!("writer_test_{}", i))
                .await
                .unwrap()
                .as_deref(),
            Some("ok")
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_sqlite_prometheus_metrics_under_concurrent_load() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn parse_prom_value(rendered: &str, metric: &str) -> Option<f64> {
        for line in rendered.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix(metric) {
                if rest.starts_with(' ') || rest.starts_with('\t') {
                    return rest.trim().parse::<f64>().ok();
                }
            }
        }
        None
    }

    let handle = crate::metrics::install_prometheus_recorder().unwrap();
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("prom_metrics.db")).unwrap();
    db.upsert_drive(&sample_drive("drv_prom", "PromDrive"))
        .await
        .unwrap();

    let before = handle.render();
    let reader_count_before =
        parse_prom_value(&before, "strmflow_sqlite_reader_wait_seconds_count").unwrap_or(0.0);
    let writer_count_before =
        parse_prom_value(&before, "strmflow_sqlite_writer_wait_seconds_count").unwrap_or(0.0);

    // Hold 3 concurrent readers and verify active_readers gauge reflects them.
    let held_count = 3usize;
    let entered = Arc::new(AtomicUsize::new(0));
    let mut release_txs = Vec::with_capacity(held_count);
    let mut held_readers = Vec::with_capacity(held_count);
    for _ in 0..held_count {
        let db_c = db.clone();
        let entered_c = Arc::clone(&entered);
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        release_txs.push(tx);
        held_readers.push(tokio::spawn(async move {
            db_c.run_blocking(move |bdb| {
                entered_c.fetch_add(1, Ordering::SeqCst);
                let _ = bdb.list_drives()?;
                rx.recv().expect("release metric reader");
                Ok(())
            })
            .await
        }));
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    while entered.load(Ordering::SeqCst) < held_count {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for metric readers"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }

    let mid = handle.render();
    let active_during = parse_prom_value(&mid, "strmflow_sqlite_active_readers").unwrap_or(0.0);
    assert!(
        active_during >= held_count as f64,
        "expected strmflow_sqlite_active_readers >= {}, got {}; scrape:\n{}",
        held_count,
        active_during,
        mid
    );

    for tx in release_txs {
        tx.send(()).unwrap();
    }
    for h in held_readers {
        h.await.unwrap().unwrap();
    }

    // Run concurrent readers and writers to exercise wait histograms and WAL growth.
    let mut load_handles = Vec::new();
    for _ in 0..8 {
        let db_c = db.clone();
        load_handles.push(tokio::spawn(async move {
            let _ = db_c.list_drives().await?;
            Ok::<(), anyhow::Error>(())
        }));
    }
    for i in 0..4 {
        let db_c = db.clone();
        load_handles.push(tokio::spawn(async move {
            db_c.set_kv(&format!("prom_k_{}", i), "value_payload_for_wal")
                .await
        }));
    }
    for h in load_handles {
        h.await.unwrap().unwrap();
    }

    let wal_bytes = db.wal_size_bytes();
    crate::metrics::refresh_scrape_gauges(Instant::now(), wal_bytes);

    let after = handle.render();
    let reader_count_after = parse_prom_value(&after, "strmflow_sqlite_reader_wait_seconds_count")
        .expect("strmflow_sqlite_reader_wait_seconds_count must be present");
    let writer_count_after = parse_prom_value(&after, "strmflow_sqlite_writer_wait_seconds_count")
        .expect("strmflow_sqlite_writer_wait_seconds_count must be present");
    let active_after = parse_prom_value(&after, "strmflow_sqlite_active_readers")
        .expect("strmflow_sqlite_active_readers must be present");
    let wal_metric = parse_prom_value(&after, "strmflow_sqlite_wal_size_bytes")
        .expect("strmflow_sqlite_wal_size_bytes must be present");

    assert!(
        reader_count_after >= reader_count_before + (held_count + 8) as f64,
        "reader wait histogram count should advance by at least {}, before={}, after={}",
        held_count + 8,
        reader_count_before,
        reader_count_after
    );
    assert!(
        writer_count_after >= writer_count_before + 4.0,
        "writer wait histogram count should advance by at least 4, before={}, after={}",
        writer_count_before,
        writer_count_after
    );
    assert!(active_after >= 0.0);
    assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
    assert_eq!(db.writer_available_permits(), 1);
    assert!(wal_bytes > 0, "WAL file should be non-empty after writes");
    assert!(wal_metric >= 0.0);
}

#[test]
fn test_checkpoint_wal_reports_busy_under_active_reader_pool_snapshot_then_truncates() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("wal_contended.db");
    let db_handle = Database::open(&db_path).unwrap();
    let db = db_handle.blocking();

    // Seed initial committed state so the reader pins an active WAL snapshot.
    db.set_kv("wal_seed", "initial").unwrap();

    // Acquire a ReaderPool connection and open a read transaction to pin the WAL read mark.
    let reader_conn = db.inner.readers.acquire_with_metrics(false, false).unwrap();
    reader_conn.execute_batch("BEGIN DEFERRED").unwrap();
    let seed_count: i64 = reader_conn
        .query_row("SELECT COUNT(*) FROM app_kv", [], |r| r.get(0))
        .unwrap();
    assert!(seed_count >= 1);

    // Append new WAL frames after the reader snapshot started so TRUNCATE cannot complete.
    db.set_kv("wal_after_snapshot", "pending_in_wal").unwrap();

    // Use a short busy_timeout for the contended probe so the test stays fast and deterministic.
    {
        let writer = db_handle.lock_writer_raw();
        writer.execute_batch("PRAGMA busy_timeout = 50;").unwrap();
    }
    let (busy_contended, log_frames, _checkpointed) = db
        .checkpoint_wal()
        .expect("contended wal_checkpoint(TRUNCATE) should return busy status");
    assert_eq!(
        busy_contended, 1,
        "checkpoint_wal must report busy == 1 while a ReaderPool snapshot is active"
    );
    assert!(
        log_frames > 0,
        "WAL must still contain frames while blocked by active reader snapshot"
    );

    // End the reader snapshot and return the connection to ReaderPool.
    reader_conn.execute_batch("COMMIT").unwrap();
    drop(reader_conn);

    {
        let writer = db_handle.lock_writer_raw();
        writer.execute_batch("PRAGMA busy_timeout = 5000;").unwrap();
    }
    let (busy_after, _log_after, _checkpointed_after) = db
        .checkpoint_wal()
        .expect("uncontended wal_checkpoint(TRUNCATE) should succeed after reader drop");
    assert_eq!(
        busy_after, 0,
        "checkpoint_wal must report busy == 0 once active ReaderPool snapshots finish"
    );

    let wal_path = db_path.with_extension("db-wal");
    if wal_path.exists() {
        assert_eq!(
            std::fs::metadata(&wal_path).unwrap().len(),
            0,
            "WAL file must be truncated to 0 bytes after uncontended checkpoint"
        );
    }
}

#[tokio::test]
async fn test_checkpoint_wal_with_timeout_interrupts_sqlite_and_releases_writer_promptly() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("wal_interrupt_timeout.db");
    let db = Database::open(&db_path).unwrap();

    // Seed initial committed state so a ReaderPool snapshot pins the WAL read mark.
    db.set_kv("wal_interrupt_seed", "initial").await.unwrap();

    let blocking = db.blocking();
    let reader_conn = blocking
        .inner
        .readers
        .acquire_with_metrics(false, false)
        .unwrap();
    reader_conn.execute_batch("BEGIN DEFERRED").unwrap();
    let seed_count: i64 = reader_conn
        .query_row("SELECT COUNT(*) FROM app_kv", [], |r| r.get(0))
        .unwrap();
    assert!(seed_count >= 1);

    // Append new WAL frames after the reader snapshot started so PRAGMA wal_checkpoint(TRUNCATE)
    // blocks inside SQLite's 5000ms busy_timeout unless interrupted.
    db.set_kv("wal_interrupt_pending", "pending_in_wal")
        .await
        .unwrap();

    let started = std::time::Instant::now();
    let err = db
        .checkpoint_wal_with_timeout(std::time::Duration::from_millis(120))
        .await
        .expect_err("contended WAL checkpoint must time out when reader pins WAL");
    let timeout_elapsed = started.elapsed();

    assert!(
        err.to_string().contains("timed out"),
        "expected timeout error, got: {}",
        err
    );
    assert!(
        timeout_elapsed < std::time::Duration::from_secs(2),
        "interrupted WAL checkpoint must return well before 5000ms busy_timeout, took {:?}",
        timeout_elapsed
    );
    assert_eq!(
        db.writer_available_permits(),
        1,
        "writer_sem permit must be released promptly after interrupted checkpoint timeout"
    );

    // A subsequent write must proceed promptly without stalling behind an orphaned checkpoint.
    let write_started = std::time::Instant::now();
    db.set_kv("wal_after_interrupt", "written").await.unwrap();
    let write_elapsed = write_started.elapsed();
    assert!(
        write_elapsed < std::time::Duration::from_secs(2),
        "subsequent write after interrupted WAL checkpoint should not wait for busy_timeout, took {:?}",
        write_elapsed
    );
    assert_eq!(
        db.get_kv("wal_after_interrupt").await.unwrap().as_deref(),
        Some("written")
    );

    reader_conn.execute_batch("COMMIT").unwrap();
    drop(reader_conn);

    let (busy_after, _, _) = db
        .checkpoint_wal_with_timeout(std::time::Duration::from_secs(5))
        .await
        .expect("WAL checkpoint should succeed after releasing reader snapshot");
    assert_eq!(busy_after, 0);
}

#[tokio::test]
async fn test_journal_size_limit_pragma_and_bulk_drive_ops_truncate_wal() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("wal_limit_bulk.db");
    let db = Database::open(&db_path).unwrap();

    let limit: i64 = {
        let writer = db.lock_writer_raw();
        writer
            .query_row("PRAGMA journal_size_limit", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(
        limit, SQLITE_JOURNAL_SIZE_LIMIT_BYTES,
        "writer connection must configure PRAGMA journal_size_limit to 64 MiB"
    );

    let drive = sample_drive("drv_wal_bulk", "WalBulkDrive");
    db.upsert_drive(&drive).await.unwrap();
    let nodes = make_bulk_nodes("drv_wal_bulk", "BulkWal", 64);

    db.replace_drive_tree(&drive, &nodes).await.unwrap();
    let (busy_replace, _, _) = db
        .checkpoint_wal_with_timeout(std::time::Duration::from_secs(10))
        .await
        .expect("explicit WAL checkpoint after replace_drive_tree must succeed");
    assert_eq!(
        busy_replace, 0,
        "WAL checkpoint after replace_drive_tree must not be busy"
    );
    assert_eq!(
        db.wal_size_bytes(),
        0,
        "WAL must be truncated to 0 bytes after replace_drive_tree checkpoint"
    );

    db.delete_drive("drv_wal_bulk").await.unwrap();
    let (busy_delete, _, _) = db
        .checkpoint_wal_with_timeout(std::time::Duration::from_secs(10))
        .await
        .expect("explicit WAL checkpoint after delete_drive must succeed");
    assert_eq!(
        busy_delete, 0,
        "WAL checkpoint after delete_drive must not be busy"
    );
    assert_eq!(
        db.wal_size_bytes(),
        0,
        "WAL must be truncated to 0 bytes after delete_drive checkpoint"
    );
}

#[test]
fn test_database_open_configures_full_synchronous_wal_and_reader_pool() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("full_sync_wal.db")).unwrap();

    let (journal_mode, synchronous, busy_timeout): (String, i64, i64) = {
        let writer = db.lock_writer_raw();
        let jm: String = writer
            .query_row("PRAGMA journal_mode", [], |r| r.get(0))
            .unwrap();
        let sync_val: i64 = writer
            .query_row("PRAGMA synchronous", [], |r| r.get(0))
            .unwrap();
        let busy_ms: i64 = writer
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap();
        (jm, sync_val, busy_ms)
    };

    assert_eq!(journal_mode.to_ascii_lowercase(), "wal");
    assert_eq!(
        synchronous, 2,
        "PRAGMA synchronous must be FULL (2) for WAL crash durability"
    );
    assert_eq!(busy_timeout, SQLITE_WRITER_BUSY_TIMEOUT.as_millis() as i64);
    assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
    assert_eq!(db.open_reader_connections(), READER_POOL_SIZE);
}

#[tokio::test]
async fn test_checkpoint_wal_with_timeout_restores_busy_timeout_after_contention_and_bulk() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("wal_restore_busy.db")).unwrap();
    db.set_kv("seed", "1").await.unwrap();

    let blocking = db.blocking();
    let reader_conn = blocking
        .inner
        .readers
        .acquire_with_metrics(false, false)
        .unwrap();
    reader_conn.execute_batch("BEGIN DEFERRED").unwrap();
    let _: i64 = reader_conn
        .query_row("SELECT COUNT(*) FROM app_kv", [], |r| r.get(0))
        .unwrap();

    db.set_kv("pending", "2").await.unwrap();

    let err = db
        .checkpoint_wal_with_timeout(Duration::from_millis(120))
        .await
        .expect_err("contended checkpoint must time out cleanly");
    assert!(err.to_string().contains("timed out"));
    assert_eq!(
        db.writer_available_permits(),
        1,
        "writer_sem permit must be released with no leaked blocking task"
    );

    let busy_after_timeout: i64 = {
        let writer = db.lock_writer_raw();
        writer
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(
        busy_after_timeout,
        SQLITE_WRITER_BUSY_TIMEOUT.as_millis() as i64,
        "PRAGMA busy_timeout must be restored after timed-out checkpoint"
    );

    reader_conn.execute_batch("COMMIT").unwrap();
    drop(reader_conn);

    let (busy_ok, _, _) = db
        .checkpoint_wal_with_timeout(BULK_WAL_CHECKPOINT_TIMEOUT)
        .await
        .expect("uncontended bulk checkpoint must succeed");
    assert_eq!(busy_ok, 0);

    let busy_after_bulk: i64 = {
        let writer = db.lock_writer_raw();
        writer
            .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
            .unwrap()
    };
    assert_eq!(
        busy_after_bulk,
        SQLITE_WRITER_BUSY_TIMEOUT.as_millis() as i64,
        "PRAGMA busy_timeout must be restored after non-shutdown bulk checkpoint"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_drain_and_close_readers_waits_for_active_reader_and_drops_pool() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drain_readers.db")).unwrap();
    db.set_kv("k", "v").await.unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

    let db_reader = db.clone();
    let reader_task = tokio::spawn(async move {
        db_reader
            .run_blocking(move |bdb| {
                let _ = bdb.get_kv("k")?;
                let _ = entered_tx.send(());
                let _ = release_rx.recv();
                Ok(())
            })
            .await
    });

    tokio::time::timeout(Duration::from_secs(2), entered_rx)
        .await
        .expect("active reader should enter run_blocking")
        .unwrap();
    assert_eq!(db.open_reader_connections(), READER_POOL_SIZE);

    let db_drain = db.clone();
    let drain_task = tokio::spawn(async move {
        db_drain
            .drain_and_close_readers(Duration::from_secs(2))
            .await
    });

    // Release the active reader shortly after drain starts so it finishes within budget.
    tokio::time::sleep(Duration::from_millis(30)).await;
    release_tx.send(()).unwrap();

    reader_task.await.unwrap().unwrap();
    let drained = drain_task.await.unwrap();
    assert!(drained, "active reader should drain cleanly within budget");
    assert_eq!(
        db.open_reader_connections(),
        0,
        "all ReaderPool connections must be dropped after drain"
    );
    assert!(
        db.run_blocking(|bdb| bdb.get_kv("k")).await.is_err(),
        "new async reads must fail after reader_sem is closed"
    );
    assert!(
        db.drain_and_close_readers(Duration::from_millis(50)).await,
        "drain_and_close_readers must be idempotent"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_multi_query_run_blocking_fails_cleanly_after_drain_timeout() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drain_multi_query.db")).unwrap();
    db.set_kv("k1", "v1").await.unwrap();
    db.set_kv("k2", "v2").await.unwrap();

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel::<()>();
    let (continue_tx, continue_rx) = std::sync::mpsc::channel::<()>();

    let db_reader = db.clone();
    let reader_task = tokio::spawn(async move {
        db_reader
            .run_blocking(move |bdb| {
                let first = bdb.get_kv("k1")?;
                assert_eq!(first.as_deref(), Some("v1"));
                let _ = entered_tx.send(());
                let _ = continue_rx.recv();
                bdb.get_kv("k2")
            })
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), entered_rx)
        .await
        .expect("multi-query reader should complete first query")
        .unwrap();

    // First drain times out while the reader is parked between queries.
    let first_drain = db.drain_and_close_readers(Duration::from_millis(40)).await;
    assert!(
        !first_drain,
        "drain must report false while an async reader is still in-flight"
    );

    // A second drain while the reader is still in-flight between queries must also return false.
    let retry_drain = db.drain_and_close_readers(Duration::from_millis(40)).await;
    assert!(
        !retry_drain,
        "retry drain must not falsely report drained while an async reader is still active"
    );

    // Letting the reader run its second query must fail cleanly instead of hanging.
    continue_tx.send(()).unwrap();
    let second_res = tokio::time::timeout(Duration::from_secs(5), reader_task)
        .await
        .expect("second query after close_and_drain must not hang")
        .unwrap();
    let err = second_res.expect_err("second query must fail after reader pool closed");
    assert!(
        err.to_string().contains("SQLite reader pool closed"),
        "unexpected error for closed reader pool: {}",
        err
    );

    assert!(
        db.drain_and_close_readers(Duration::from_secs(2)).await,
        "drain must succeed once the in-flight reader has exited"
    );
    assert_eq!(db.open_reader_connections(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_drain_and_close_readers_rejects_queued_reader_on_timeout() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drain_queued_reader.db")).unwrap();
    db.set_kv("k", "v").await.unwrap();

    let entered = Arc::new(AtomicUsize::new(0));
    let mut release_txs = Vec::with_capacity(READER_POOL_SIZE);
    let mut held_handles = Vec::with_capacity(READER_POOL_SIZE);

    for _ in 0..READER_POOL_SIZE {
        let db_c = db.clone();
        let entered_c = Arc::clone(&entered);
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        release_txs.push(tx);
        held_handles.push(tokio::spawn(async move {
            db_c.run_blocking(move |bdb| {
                let _ = bdb.get_kv("k")?;
                entered_c.fetch_add(1, Ordering::SeqCst);
                let _ = rx.recv();
                Ok(())
            })
            .await
        }));
    }

    let deadline = Instant::now() + Duration::from_secs(5);
    while entered.load(Ordering::SeqCst) < READER_POOL_SIZE {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for all reader permits to be held"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(db.reader_available_permits(), 0);

    let queued_entered_blocking = Arc::new(AtomicBool::new(false));
    let queued_entered_c = Arc::clone(&queued_entered_blocking);
    let db_queued = db.clone();
    let queued_handle = tokio::spawn(async move {
        db_queued
            .run_blocking(move |bdb| {
                queued_entered_c.store(true, Ordering::SeqCst);
                bdb.get_kv("k")
            })
            .await
    });

    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(!queued_handle.is_finished());

    let drained = db.drain_and_close_readers(Duration::from_millis(40)).await;
    assert!(
        !drained,
        "drain should time out while held readers are blocked"
    );

    let queued_res = tokio::time::timeout(Duration::from_secs(5), queued_handle)
        .await
        .expect("queued reader should fail promptly once reader_sem is closed")
        .unwrap();
    assert!(
        queued_res.is_err(),
        "queued reader must fail instead of entering spawn_blocking"
    );
    assert!(
        !queued_entered_blocking.load(Ordering::SeqCst),
        "queued reader must never enter spawn_blocking after drain closes reader_sem"
    );

    for tx in release_txs {
        tx.send(()).unwrap();
    }
    for h in held_handles {
        h.await.unwrap().unwrap();
    }

    assert!(db.drain_and_close_readers(Duration::from_secs(2)).await);
    assert_eq!(db.open_reader_connections(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_concurrent_writer_rollback_preserves_reader_snapshot_and_permits() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("concurrent_rollback_isolation.db")).unwrap();
    let drive = sample_drive("drv_rb_iso", "IsoDrive");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(
        &drive,
        &[sample_node(
            "committed_1",
            "drv_rb_iso",
            "drv_rb_iso",
            "committed.mkv",
            false,
        )],
    )
    .await
    .unwrap();

    let (tx_started_tx, tx_started_rx) = tokio::sync::oneshot::channel::<()>();
    let (abort_tx, abort_rx) = std::sync::mpsc::channel::<()>();

    // Open an uncommitted write transaction inside run_blocking_write, hold it while readers
    // verify WAL snapshot isolation, then roll it back by returning Err.
    let db_writer = db.clone();
    let writer_handle = tokio::spawn(async move {
        db_writer
            .run_blocking_write(move |wdb| {
                let mut conn = wdb.lock_writer();
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                tx.execute(
                    "INSERT INTO gd_nodes (
                        id, drive_id, parent_id, name, mime_type, is_dir, size,
                        md5_checksum, modified_time, shortcut_target_id, shortcut_target_mime, trashed
                    ) VALUES ('uncommitted_rb', 'drv_rb_iso', 'drv_rb_iso', 'ghost.mkv', 'video/x-matroska', 0, 512, '', 1000, '', '', 0)",
                    [],
                )?;
                let _ = tx_started_tx.send(());
                abort_rx.recv().expect("abort signal");
                drop(tx);
                Err::<(), anyhow::Error>(anyhow::anyhow!("deliberate writer rollback"))
            })
            .await
    });

    tokio::time::timeout(Duration::from_secs(5), tx_started_rx)
        .await
        .expect("writer transaction should start")
        .unwrap();

    // Concurrent async readers must not see the uncommitted row.
    let mut reader_handles = Vec::new();
    for _ in 0..4 {
        let db_r = db.clone();
        reader_handles.push(tokio::spawn(async move {
            let uncommitted = db_r.get_node("uncommitted_rb").await.unwrap();
            let committed = db_r.get_node("committed_1").await.unwrap();
            (uncommitted.is_none(), committed.is_some())
        }));
    }
    for h in reader_handles {
        let (no_uncommitted, has_committed) = h.await.unwrap();
        assert!(
            no_uncommitted,
            "readers must never observe uncommitted rows"
        );
        assert!(
            has_committed,
            "readers must continue observing committed rows"
        );
    }

    abort_tx.send(()).unwrap();
    let write_err = writer_handle
        .await
        .unwrap()
        .expect_err("writer closure must propagate rollback error");
    assert!(write_err.to_string().contains("deliberate writer rollback"));

    // Permits must be restored and subsequent writes must succeed cleanly.
    assert_eq!(db.writer_available_permits(), 1);
    assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
    assert!(db.get_node("uncommitted_rb").await.unwrap().is_none());

    db.set_kv("after_rollback_ok", "yes").await.unwrap();
    assert_eq!(
        db.get_kv("after_rollback_ok").await.unwrap().as_deref(),
        Some("yes")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn test_concurrent_readers_and_writers_under_async_load_with_rollbacks() {
    let tmp = TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("async_mixed_rollbacks.db")).unwrap();
    let drive = sample_drive("drv_mix_rb", "MixRbDrive");
    db.upsert_drive(&drive).await.unwrap();
    db.replace_drive_tree(&drive, &[]).await.unwrap();

    {
        let conn = db.lock_writer_raw();
        conn.execute_batch(
            "CREATE TRIGGER abort_odd_nodes BEFORE INSERT ON gd_nodes
             WHEN NEW.id LIKE 'fail_%'
             BEGIN
                 SELECT RAISE(ABORT, 'injected_concurrent_abort');
             END;",
        )
        .unwrap();
    }

    let mut join_set = tokio::task::JoinSet::new();

    // Spawn 8 committing writers and 8 rolling-back writers concurrently.
    for i in 0..8usize {
        let db_ok = db.clone();
        join_set.spawn(async move {
            let n = sample_node(
                &format!("ok_{}", i),
                "drv_mix_rb",
                "drv_mix_rb",
                &format!("ok_{}.mkv", i),
                false,
            );
            db_ok.upsert_nodes_batch(&[n]).await.unwrap();
        });

        let db_fail = db.clone();
        join_set.spawn(async move {
            let batch = vec![
                sample_node(
                    &format!("partial_{}", i),
                    "drv_mix_rb",
                    "drv_mix_rb",
                    &format!("partial_{}.mkv", i),
                    false,
                ),
                sample_node(
                    &format!("fail_{}", i),
                    "drv_mix_rb",
                    "drv_mix_rb",
                    &format!("fail_{}.mkv", i),
                    false,
                ),
            ];
            let err = db_fail
                .upsert_nodes_batch(&batch)
                .await
                .expect_err("failing batch must roll back");
            assert!(err.to_string().contains("injected_concurrent_abort"));
        });
    }

    // Spawn 12 concurrent readers observing consistent snapshots throughout.
    for _ in 0..12usize {
        let db_r = db.clone();
        join_set.spawn(async move {
            for _ in 0..10 {
                let children = db_r
                    .run_blocking(|bdb| bdb.browse_children("drv_mix_rb", "drv_mix_rb"))
                    .await
                    .unwrap();
                for child in children {
                    assert!(
                        !child.id.starts_with("partial_") && !child.id.starts_with("fail_"),
                        "rolled-back node {} must never be visible to readers",
                        child.id
                    );
                }
            }
        });
    }

    while let Some(res) = join_set.join_next().await {
        res.expect("concurrent async task must not panic");
    }

    let final_children = db
        .run_blocking(|bdb| bdb.browse_children("drv_mix_rb", "drv_mix_rb"))
        .await
        .unwrap();
    assert_eq!(final_children.len(), 8);
    assert!(final_children.iter().all(|n| n.id.starts_with("ok_")));
    assert_eq!(db.writer_available_permits(), 1);
    assert_eq!(db.reader_available_permits(), READER_POOL_SIZE);
}
