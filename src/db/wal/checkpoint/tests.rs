use super::execute::run_cancellable_wal_checkpoint;
use super::policy::{
    busy_retry_step, clamp_checkpoint_timeout, compute_busy_budget,
    should_report_checkpoint_timeout, MAX_WAL_CHECKPOINT_TIMEOUT,
};
use super::stats::{report_best_effort_checkpoint_result, wal_file_path};
use crate::db::test_helpers::{sample_drive, sample_node};
use crate::db::wal::SQLITE_WRITER_BUSY_TIMEOUT;
use crate::db::Database;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;

#[test]
fn compute_busy_budget_leaves_headroom_below_remaining_timeout() {
    assert_eq!(
        compute_busy_budget(Duration::ZERO),
        Duration::from_millis(1)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(1)),
        Duration::from_millis(1)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(2)),
        Duration::from_millis(1)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(19)),
        Duration::from_micros(9_500)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(20)),
        Duration::from_millis(10)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(21)),
        Duration::from_millis(11)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_millis(120)),
        Duration::from_millis(110)
    );
    assert_eq!(
        compute_busy_budget(Duration::from_secs(3)),
        Duration::from_millis(2990)
    );
}

#[test]
fn busy_retry_step_follows_expected_backoff_schedule() {
    assert_eq!(busy_retry_step(-1), Duration::from_millis(20));
    assert_eq!(busy_retry_step(i32::MIN), Duration::from_millis(20));
    assert_eq!(busy_retry_step(0), Duration::from_millis(1));
    assert_eq!(busy_retry_step(1), Duration::from_millis(2));
    assert_eq!(busy_retry_step(2), Duration::from_millis(5));
    assert_eq!(busy_retry_step(3), Duration::from_millis(10));
    assert_eq!(busy_retry_step(4), Duration::from_millis(20));
    assert_eq!(busy_retry_step(100), Duration::from_millis(20));
    assert_eq!(busy_retry_step(i32::MAX), Duration::from_millis(20));
}

#[test]
fn should_report_checkpoint_timeout_requires_busy_and_timeout_or_cancel() {
    assert!(!should_report_checkpoint_timeout(0, false, false));
    assert!(!should_report_checkpoint_timeout(0, true, false));
    assert!(!should_report_checkpoint_timeout(0, false, true));
    assert!(!should_report_checkpoint_timeout(0, true, true));
    assert!(!should_report_checkpoint_timeout(1, false, false));
    assert!(should_report_checkpoint_timeout(1, true, false));
    assert!(should_report_checkpoint_timeout(1, false, true));
    assert!(should_report_checkpoint_timeout(1, true, true));
    assert!(should_report_checkpoint_timeout(-1, true, false));
}

#[test]
fn wal_file_path_appends_wal_suffix_without_replacing_extension() {
    assert_eq!(
        wal_file_path(Path::new("/var/lib/strmflow/data.db")),
        PathBuf::from("/var/lib/strmflow/data.db-wal")
    );
    assert_eq!(
        wal_file_path(Path::new("/var/lib/strmflow/strmflow")),
        PathBuf::from("/var/lib/strmflow/strmflow-wal")
    );
    assert_eq!(
        wal_file_path(Path::new("nested.v1.sqlite3")),
        PathBuf::from("nested.v1.sqlite3-wal")
    );
}

#[test]
fn report_best_effort_checkpoint_result_maps_busy_and_errors_to_false() {
    assert!(report_best_effort_checkpoint_result("test", Ok((0, 4, 4))));
    assert!(!report_best_effort_checkpoint_result("test", Ok((1, 4, 2))));
    assert!(!report_best_effort_checkpoint_result(
        "test",
        Err(anyhow::anyhow!("boom"))
    ));
}

#[tokio::test]
async fn wal_size_and_checkpoint_truncate_reset_wal_bytes() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("wal_truncate.db");
    let db = Database::open(&db_path).expect("open db");

    let drive = sample_drive("drv_wal", "WalDrive");
    db.blocking().upsert_drive(&drive).expect("upsert drive");
    let nodes: Vec<_> = (0..64)
        .map(|i| {
            sample_node(
                &format!("n_{i}"),
                "drv_wal",
                "drv_wal",
                &format!("Episode_{i:03}.mkv"),
                false,
            )
        })
        .collect();
    db.blocking()
        .replace_drive_tree(&drive, &nodes)
        .expect("replace drive tree");

    let sync_before = db.wal_size_bytes();
    let async_before = db.wal_size_bytes_async().await;
    assert_eq!(sync_before, async_before);
    assert!(sync_before > 0, "expected non-empty WAL after bulk writes");

    let (busy, _, _) = db.checkpoint_wal().await.expect("checkpoint_wal");
    assert_eq!(busy, 0);
    assert_eq!(db.wal_size_bytes(), 0);
    assert_eq!(db.wal_size_bytes_async().await, 0);
}

#[tokio::test]
async fn checkpoint_wal_with_timeout_zero_duration_releases_permit() {
    let tmp = TempDir::new().expect("tempdir");
    let db = Database::open(&tmp.path().join("wal_zero.db")).expect("open db");

    let err = db
        .checkpoint_wal_with_timeout(Duration::ZERO)
        .await
        .expect_err("zero timeout should fail");
    assert!(err.to_string().contains("timed out"));
    assert_eq!(db.writer_available_permits(), 1);
    assert_eq!(*db.inner.wal_checkpoint_state.lock(), None);
}

#[tokio::test]
async fn checkpoint_wal_with_timeout_handles_contended_and_closed_writer_sem() {
    let tmp = TempDir::new().expect("tempdir");
    let db = Database::open(&tmp.path().join("wal_sem.db")).expect("open db");

    let held_permit = Arc::clone(&db.inner.writer_sem)
        .acquire_owned()
        .await
        .expect("acquire writer permit");
    let err = db
        .checkpoint_wal_with_timeout(Duration::from_millis(20))
        .await
        .expect_err("contended writer permit should time out");
    assert!(err.to_string().contains("timed out"));
    assert!(
        !db.checkpoint_wal_best_effort("contended_test", Duration::from_millis(20))
            .await
    );
    drop(held_permit);

    assert!(
        db.checkpoint_wal_best_effort("recovered_test", Duration::from_secs(2))
            .await
    );
    assert_eq!(db.writer_available_permits(), 1);

    db.inner.writer_sem.close();
    let closed_err = db
        .checkpoint_wal_with_timeout(Duration::from_secs(1))
        .await
        .expect_err("closed writer semaphore should error");
    assert!(closed_err.to_string().contains("semaphore closed"));
}

#[tokio::test]
async fn checkpoint_wal_with_timeout_unwinds_and_restores_busy_timeout_under_reader_lock() {
    let tmp = TempDir::new().expect("tempdir");
    let db_path = tmp.path().join("wal_busy.db");
    let db = Database::open(&db_path).expect("open db");

    // Hold an open read transaction on an independent connection so TRUNCATE cannot
    // reset the WAL while newer frames exist.
    let reader = rusqlite::Connection::open(&db_path).expect("open reader connection");
    reader
        .execute_batch("BEGIN DEFERRED")
        .expect("begin reader tx");
    let _: i64 = reader
        .query_row("SELECT COUNT(*) FROM app_kv", [], |r| r.get(0))
        .expect("pin WAL read mark");

    let drive = sample_drive("drv_busy", "BusyDrive");
    db.blocking().upsert_drive(&drive).expect("upsert drive");

    let err = db
        .checkpoint_wal_with_timeout(Duration::from_millis(60))
        .await
        .expect_err("reader-pinned WAL checkpoint should time out");
    assert!(err.to_string().contains("timed out"));
    assert_eq!(db.writer_available_permits(), 1);
    assert_eq!(*db.inner.wal_checkpoint_state.lock(), None);

    let restored_timeout: i64 = db
        .lock_writer_raw()
        .query_row("PRAGMA busy_timeout", [], |r| r.get(0))
        .expect("query restored busy_timeout");
    assert_eq!(
        restored_timeout,
        SQLITE_WRITER_BUSY_TIMEOUT.as_millis() as i64
    );

    reader.execute_batch("COMMIT").expect("release reader tx");
    let (busy, _, _) = db
        .checkpoint_wal_with_timeout(Duration::from_secs(2))
        .await
        .expect("checkpoint should succeed after reader releases WAL");
    assert_eq!(busy, 0);
}

#[test]
fn run_cancellable_wal_checkpoint_bails_when_pre_cancelled() {
    let tmp = TempDir::new().expect("tempdir");
    let db = Database::open(&tmp.path().join("wal_precancel.db")).expect("open db");
    let cancelled = Arc::new(AtomicBool::new(true));

    let err = run_cancellable_wal_checkpoint(
        &db.blocking(),
        42,
        Duration::from_millis(50),
        Duration::from_millis(100),
        &cancelled,
    )
    .expect_err("pre-cancelled checkpoint must bail");
    assert!(err.to_string().contains("cancelled before execution"));
    assert_eq!(*db.inner.wal_checkpoint_state.lock(), None);
}

#[test]
fn clamp_checkpoint_timeout_bounds_extreme_durations() {
    assert_eq!(clamp_checkpoint_timeout(Duration::ZERO), Duration::ZERO);
    assert_eq!(
        clamp_checkpoint_timeout(Duration::from_secs(3)),
        Duration::from_secs(3)
    );
    assert_eq!(
        clamp_checkpoint_timeout(Duration::MAX),
        MAX_WAL_CHECKPOINT_TIMEOUT
    );
}

#[tokio::test]
async fn checkpoint_wal_with_timeout_handles_duration_max_without_overflow() {
    let tmp = TempDir::new().expect("tempdir");
    let db = Database::open(&tmp.path().join("wal_max_dur.db")).expect("open db");

    let (busy, _, _) = db
        .checkpoint_wal_with_timeout(Duration::MAX)
        .await
        .expect("Duration::MAX checkpoint should clamp and succeed");
    assert_eq!(busy, 0);
    assert_eq!(db.writer_available_permits(), 1);
    assert_eq!(*db.inner.wal_checkpoint_state.lock(), None);
}

#[tokio::test]
async fn checkpoint_wal_with_timeout_zero_duration_skips_writer_acquire_and_closed_sem_wins() {
    let tmp = TempDir::new().expect("tempdir");
    let db = Database::open(&tmp.path().join("wal_zero_fast.db")).expect("open db");
    db.reset_query_stats();

    let err = db
        .checkpoint_wal_with_timeout(Duration::ZERO)
        .await
        .expect_err("zero timeout should fail fast");
    assert!(err.to_string().contains("timed out"));
    assert_eq!(db.query_stats().blocking_write_calls, 0);
    assert_eq!(db.writer_available_permits(), 1);

    db.inner.writer_sem.close();
    let closed_err = db
        .checkpoint_wal_with_timeout(Duration::ZERO)
        .await
        .expect_err("closed writer sem should fail before zero timeout");
    assert!(closed_err.to_string().contains("semaphore closed"));
}
