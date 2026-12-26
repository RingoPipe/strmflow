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

#[test]
fn test_blocking_fs_policy_format_timeout_budget_and_tier_selection() {
    assert_eq!(policy::format_timeout_budget(Duration::ZERO), "0ms");
    assert_eq!(
        policy::format_timeout_budget(Duration::from_millis(500)),
        "500ms"
    );
    assert_eq!(
        policy::format_timeout_budget(Duration::from_millis(999)),
        "999ms"
    );
    assert_eq!(policy::format_timeout_budget(Duration::from_secs(1)), "1s");
    assert_eq!(
        policy::format_timeout_budget(Duration::from_secs(30)),
        "30s"
    );
    assert_eq!(
        policy::format_timeout_budget(Duration::from_millis(1500)),
        "1500ms"
    );

    assert!(BLOCKING_FS_INTERACTIVE_TIMEOUT > Duration::ZERO);
    assert!(BLOCKING_FS_BULK_TIMEOUT >= BLOCKING_FS_INTERACTIVE_TIMEOUT);

    let sem = Arc::new(Semaphore::new(1));
    let interactive = Duration::from_millis(123);
    let bulk = Duration::from_secs(7);
    let (_tmp, coord) = build_test_coord(sem, interactive, bulk);
    assert_eq!(BlockingFsTier::Interactive.timeout_for(&coord), interactive);
    assert_eq!(BlockingFsTier::Bulk.timeout_for(&coord), bulk);
}

#[test]
fn test_blocking_fs_cancel_predicates_and_drop_guard() {
    assert!(is_blocking_fs_timeout_error(&format!(
        "{}读取目录超时",
        BLOCKING_FS_TIMEOUT_PREFIX
    )));
    assert!(!is_blocking_fs_timeout_error(""));
    assert!(!is_blocking_fs_timeout_error(&format!(
        "prefix {}",
        BLOCKING_FS_TIMEOUT_PREFIX
    )));
    assert!(!is_blocking_fs_timeout_error(
        BLOCKING_FS_UNAVAILABLE_PREFIX
    ));

    assert!(is_blocking_fs_unavailable_error(&format!(
        "{}并发队列繁忙",
        BLOCKING_FS_UNAVAILABLE_PREFIX
    )));
    assert!(!is_blocking_fs_unavailable_error(""));
    assert!(!is_blocking_fs_unavailable_error(&format!(
        "prefix {}",
        BLOCKING_FS_UNAVAILABLE_PREFIX
    )));
    assert!(!is_blocking_fs_unavailable_error(
        BLOCKING_FS_TIMEOUT_PREFIX
    ));

    let cancel_flag = AtomicBool::new(false);
    assert!(check_blocking_fs_cancelled(&cancel_flag, "扫描本地").is_ok());
    cancel_flag.store(true, Ordering::Release);
    let cancelled_err = check_blocking_fs_cancelled(&cancel_flag, "扫描本地").unwrap_err();
    let cancelled_msg = cancelled_err.to_string();
    assert!(is_blocking_fs_timeout_error(&cancelled_msg));
    assert!(cancelled_msg.contains("扫描本地"));

    let armed_flag = Arc::new(AtomicBool::new(false));
    {
        let _guard = cancel::CancelOnDrop::new(Arc::clone(&armed_flag));
    }
    assert!(
        armed_flag.load(Ordering::Acquire),
        "armed CancelOnDrop must set cancellation flag on drop"
    );

    let disarmed_flag = Arc::new(AtomicBool::new(false));
    {
        let mut guard = cancel::CancelOnDrop::new(Arc::clone(&disarmed_flag));
        guard.disarm();
    }
    assert!(
        !disarmed_flag.load(Ordering::Acquire),
        "disarmed CancelOnDrop must leave cancellation flag unset on drop"
    );
}

#[tokio::test]
async fn test_blocking_fs_runner_propagates_errors_and_panics_and_releases_permit() {
    let sem = Arc::new(Semaphore::new(1));
    let (_tmp, coord) = build_test_coord(
        Arc::clone(&sem),
        Duration::from_secs(2),
        Duration::from_secs(5),
    );

    let custom_err = run_blocking_fs_cancellable(
        &coord,
        BlockingFsTier::Interactive,
        "测试业务错误",
        |_cancel| Err::<(), _>(anyhow::anyhow!("custom io failure")),
    )
    .await
    .unwrap_err();
    assert_eq!(custom_err.to_string(), "custom io failure");
    assert!(!is_blocking_fs_timeout_error(&custom_err.to_string()));
    assert!(!is_blocking_fs_unavailable_error(&custom_err.to_string()));
    assert_eq!(sem.available_permits(), 1);

    let panic_err = run_blocking_fs(
        &coord,
        BlockingFsTier::Bulk,
        "测试任务恐慌",
        || -> anyhow::Result<()> { panic!("boom in blocking worker") },
    )
    .await
    .unwrap_err();
    let panic_msg = panic_err.to_string();
    assert!(panic_msg.contains("测试任务恐慌"));
    assert!(panic_msg.contains("任务异常"));
    assert!(!is_blocking_fs_timeout_error(&panic_msg));
    assert!(!is_blocking_fs_unavailable_error(&panic_msg));
    assert_eq!(sem.available_permits(), 1);
}

#[tokio::test]
async fn test_blocking_fs_runner_sets_cancel_on_future_drop_and_formats_bulk_timeout() {
    let sem = Arc::new(Semaphore::new(1));
    let (_tmp, coord) = build_test_coord(
        Arc::clone(&sem),
        Duration::from_secs(2),
        Duration::from_millis(50),
    );

    let (entered_tx, entered_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let observed_cancel = Arc::new(AtomicBool::new(false));
    let observed_cancel_bg = Arc::clone(&observed_cancel);

    let fut = run_blocking_fs_cancellable(
        &coord,
        BlockingFsTier::Interactive,
        "测试主动取消",
        move |cancel| {
            let _ = entered_tx.send(());
            let _ = release_rx.recv();
            observed_cancel_bg.store(cancel.load(Ordering::Acquire), Ordering::Release);
            Ok(())
        },
    );
    let mut fut = Box::pin(fut);
    tokio::select! {
        _ = &mut fut => panic!("blocking closure should wait for release signal"),
        res = entered_rx => res.expect("blocking closure must enter"),
    }
    drop(fut);

    assert!(
        sem.try_acquire().is_err(),
        "permit must remain held until blocking closure exits after future drop"
    );
    release_tx.send(()).unwrap();
    let regained = tokio::time::timeout(Duration::from_secs(5), sem.acquire())
        .await
        .expect("permit must be released once blocking closure exits")
        .unwrap();
    drop(regained);
    assert!(
        observed_cancel.load(Ordering::Acquire),
        "dropping in-flight future must trigger CancelOnDrop"
    );

    // Saturated Bulk tier timeout message must include the formatted bulk budget.
    let held = Arc::clone(&sem).acquire_owned().await.unwrap();
    let bulk_err = run_blocking_fs(&coord, BlockingFsTier::Bulk, "测试批量超时", || Ok(()))
        .await
        .unwrap_err();
    drop(held);
    let bulk_msg = bulk_err.to_string();
    assert!(is_blocking_fs_unavailable_error(&bulk_msg));
    assert!(bulk_msg.contains("50ms"));
}

#[tokio::test]
async fn test_blocking_fs_runner_handles_extreme_timeout_without_panic_and_bounds_concurrency() {
    let sem = Arc::new(Semaphore::new(2));
    let (_tmp, coord) = build_test_coord(Arc::clone(&sem), Duration::MAX, Duration::MAX);

    let val = run_blocking_fs(
        &coord,
        BlockingFsTier::Interactive,
        "测试超大超时",
        || Ok("ok"),
    )
    .await
    .unwrap();
    assert_eq!(val, "ok");

    let active = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let peak = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (entered_tx, mut entered_rx) = tokio::sync::mpsc::channel::<()>(2);
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();
    let release_rx = Arc::new(std::sync::Mutex::new(release_rx));

    let mut handles = Vec::new();
    for _ in 0..2 {
        let coord_c = coord.clone();
        let active_c = Arc::clone(&active);
        let peak_c = Arc::clone(&peak);
        let entered_c = entered_tx.clone();
        let rx_c = Arc::clone(&release_rx);
        handles.push(tokio::spawn(async move {
            run_blocking_fs(
                &coord_c,
                BlockingFsTier::Bulk,
                "并发槽位测试",
                move || {
                    let cur = active_c.fetch_add(1, Ordering::AcqRel) + 1;
                    peak_c.fetch_max(cur, Ordering::AcqRel);
                    let _ = entered_c.blocking_send(());
                    let _ = rx_c.lock().expect("lock").recv();
                    active_c.fetch_sub(1, Ordering::AcqRel);
                    Ok(())
                },
            )
            .await
        }));
    }

    for _ in 0..2 {
        entered_rx.recv().await.expect("worker must enter");
    }
    assert_eq!(sem.available_permits(), 0);
    assert_eq!(peak.load(Ordering::Acquire), 2);

    for _ in 0..2 {
        release_tx.send(()).unwrap();
    }
    for h in handles {
        h.await.unwrap().unwrap();
    }
    assert_eq!(sem.available_permits(), 2);
}
