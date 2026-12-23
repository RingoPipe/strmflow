use super::*;
use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::Semaphore;

fn build_test_coord(
    sem: Arc<Semaphore>,
    interactive: Duration,
    bulk: Duration,
) -> (tempfile::TempDir, SyncCoordinator) {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("blocking_fs_test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher)
        .with_disk_logging_disabled()
        .with_blocking_fs_semaphore(sem)
        .with_blocking_fs_timeouts(interactive, bulk);
    (tmp, coord)
}

#[tokio::test]
async fn test_blocking_fs_runner_enforces_permits_and_maps_closed_or_saturated() {
    let sem = Arc::new(Semaphore::new(1));
    let (_tmp, coord) = build_test_coord(
        Arc::clone(&sem),
        Duration::from_millis(80),
        Duration::from_millis(200),
    );

    let held = Arc::clone(&sem).acquire_owned().await.unwrap();
    let sat_err = run_blocking_fs(&coord, BlockingFsTier::Interactive, "测试饱和", || {
        Ok(())
    })
    .await
    .unwrap_err();
    assert!(
        is_blocking_fs_unavailable_error(&sat_err.to_string()),
        "expected unavailable error for saturated semaphore, got: {}",
        sat_err
    );

    drop(held);
    let ok = run_blocking_fs(&coord, BlockingFsTier::Interactive, "测试恢复", || {
        Ok(42)
    })
    .await
    .unwrap();
    assert_eq!(ok, 42);

    sem.close();
    let closed_err = run_blocking_fs(&coord, BlockingFsTier::Interactive, "测试关闭", || {
        Ok(())
    })
    .await
    .unwrap_err();
    assert!(
        is_blocking_fs_unavailable_error(&closed_err.to_string()),
        "expected unavailable error for closed semaphore, got: {}",
        closed_err
    );
}

#[tokio::test]
async fn test_blocking_fs_runner_keeps_permit_alive_and_sets_cancel_on_timeout() {
    let sem = Arc::new(Semaphore::new(1));
    let (_tmp, coord) = build_test_coord(
        Arc::clone(&sem),
        Duration::from_millis(60),
        Duration::from_millis(120),
    );

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let observed_cancel = Arc::new(AtomicBool::new(false));
    let observed_cancel_bg = Arc::clone(&observed_cancel);

    let err = run_blocking_fs_cancellable(
        &coord,
        BlockingFsTier::Interactive,
        "测试阻塞超时",
        move |cancel| {
            let _ = entered_tx.send(());
            let _ = release_rx.recv();
            observed_cancel_bg.store(cancel.load(Ordering::Acquire), Ordering::Release);
            Ok(())
        },
    )
    .await
    .unwrap_err();

    entered_rx.await.unwrap();
    assert!(
        is_blocking_fs_timeout_error(&err.to_string()),
        "expected timeout error, got: {}",
        err
    );
    assert!(
        sem.try_acquire().is_err(),
        "permit must remain held while the timed-out blocking closure is still running"
    );

    release_tx.send(()).unwrap();
    let regained = tokio::time::timeout(Duration::from_secs(5), sem.acquire())
        .await
        .expect("permit must be released once blocking closure exits")
        .unwrap();
    drop(regained);
    assert!(
        observed_cancel.load(Ordering::Acquire),
        "cooperative cancellation flag must be set when timeout fires"
    );
}
