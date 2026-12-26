use super::*;
use crate::db::Database;
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use crate::logging::LogWriteEntry;
use crate::models::*;
use chrono::Utc;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

#[tokio::test(start_paused = true)]
async fn test_job_control_pause_resume_and_cancel_wakes_immediately() {
    let ctrl = Arc::new(JobControl::new());
    assert!(!ctrl.is_paused());
    assert!(!ctrl.is_cancelled());
    assert!(!ctrl.wait_if_paused_or_cancelled().await);

    // Pause parks waiter until resume() wakes it with false
    ctrl.pause();
    assert!(ctrl.is_paused());
    let c1 = ctrl.clone();
    let started1 = Arc::new(tokio::sync::Notify::new());
    let started1_bg = started1.clone();
    let waiter = tokio::spawn(async move {
        started1_bg.notify_one();
        c1.wait_if_paused_or_cancelled().await
    });
    started1.notified().await;
    tokio::time::advance(Duration::from_secs(5)).await;
    assert!(!waiter.is_finished());
    ctrl.resume();
    let res = tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .unwrap()
        .unwrap();
    assert!(!res);

    // Cancel wakes a paused waiter immediately with true
    ctrl.pause();
    let c2 = ctrl.clone();
    let started2 = Arc::new(tokio::sync::Notify::new());
    let started2_bg = started2.clone();
    let waiter2 = tokio::spawn(async move {
        started2_bg.notify_one();
        c2.wait_if_paused_or_cancelled().await
    });
    started2.notified().await;
    tokio::time::advance(Duration::from_secs(5)).await;
    assert!(!waiter2.is_finished());
    ctrl.cancel();
    let res2 = tokio::time::timeout(Duration::from_secs(2), waiter2)
        .await
        .unwrap()
        .unwrap();
    assert!(res2);
    assert!(ctrl.is_cancelled());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_job_control_pause_resume_race_no_deadlock() {
    let ctrl = Arc::new(JobControl::new());

    // Single waiter racing pause -> wait -> resume with zero sleep
    for _ in 0..500 {
        ctrl.pause();
        let c = ctrl.clone();
        let waiter = tokio::spawn(async move { c.wait_if_paused_or_cancelled().await });
        ctrl.resume();
        let res = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("single waiter deadlocked on pause/resume race")
            .unwrap();
        assert!(!res);
    }

    // Multiple concurrent waiters racing pause -> wait -> resume with zero sleep
    for _ in 0..250 {
        ctrl.pause();
        let waiters: Vec<_> = (0..6)
            .map(|_| {
                let c = ctrl.clone();
                tokio::spawn(async move { c.wait_if_paused_or_cancelled().await })
            })
            .collect();
        ctrl.resume();
        for waiter in waiters {
            let res = tokio::time::timeout(Duration::from_secs(2), waiter)
                .await
                .expect("concurrent waiter deadlocked on pause/resume race")
                .unwrap();
            assert!(!res);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_job_control_pause_cancel_race_no_deadlock() {
    // Single waiter racing pause -> wait -> cancel with zero sleep
    for _ in 0..500 {
        let ctrl = Arc::new(JobControl::new());
        ctrl.pause();
        let c = ctrl.clone();
        let waiter = tokio::spawn(async move { c.wait_if_paused_or_cancelled().await });
        ctrl.cancel();
        let res = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("single waiter deadlocked on pause/cancel race")
            .unwrap();
        assert!(res);
        assert!(ctrl.is_cancelled());
    }

    // Multiple concurrent waiters racing pause -> wait -> cancel with zero sleep
    for _ in 0..250 {
        let ctrl = Arc::new(JobControl::new());
        ctrl.pause();
        let waiters: Vec<_> = (0..6)
            .map(|_| {
                let c = ctrl.clone();
                tokio::spawn(async move { c.wait_if_paused_or_cancelled().await })
            })
            .collect();
        ctrl.cancel();
        for waiter in waiters {
            let res = tokio::time::timeout(Duration::from_secs(2), waiter)
                .await
                .expect("concurrent waiter deadlocked on pause/cancel race")
                .unwrap();
            assert!(res);
        }
        assert!(ctrl.is_cancelled());
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_job_control_rapid_pause_resume_cancel_transitions_multiple_waiters() {
    let ctrl = Arc::new(JobControl::new());
    let waiters: Vec<_> = (0..6)
        .map(|_| {
            let c = ctrl.clone();
            tokio::spawn(async move {
                while !c.wait_if_paused_or_cancelled().await {
                    tokio::task::yield_now().await;
                }
                true
            })
        })
        .collect();

    for _ in 0..200 {
        ctrl.pause();
        tokio::task::yield_now().await;
        ctrl.resume();
    }
    ctrl.pause();
    ctrl.cancel();

    for waiter in waiters {
        let res = tokio::time::timeout(Duration::from_secs(2), waiter)
            .await
            .expect("waiter deadlocked during rapid pause/resume/cancel transitions")
            .unwrap();
        assert!(res);
    }
    assert!(ctrl.is_cancelled());
}

#[tokio::test(start_paused = true)]
async fn test_job_control_cancelled_wakeup_and_already_cancelled() {
    // Already cancelled resolves immediately
    let ctrl_done = JobControl::new();
    ctrl_done.cancel();
    let started_done = tokio::time::Instant::now();
    tokio::time::timeout(Duration::from_secs(2), ctrl_done.cancelled())
        .await
        .expect("already-cancelled JobControl::cancelled() should resolve immediately");
    assert_eq!(started_done.elapsed(), Duration::ZERO);

    // Ignores pause/resume notifications and wakes immediately on cancel()
    let ctrl = Arc::new(JobControl::new());
    let ctrl_waiter = ctrl.clone();
    let waiter_started = Arc::new(tokio::sync::Notify::new());
    let waiter_started_bg = waiter_started.clone();
    let waiter = tokio::spawn(async move {
        let cancelled = ctrl_waiter.cancelled();
        tokio::pin!(cancelled);
        waiter_started_bg.notify_one();
        cancelled.await;
    });

    waiter_started.notified().await;
    tokio::task::yield_now().await;
    ctrl.pause();
    ctrl.resume();
    tokio::time::advance(Duration::from_secs(5)).await;
    assert!(
        !waiter.is_finished(),
        "pause/resume must not resolve JobControl::cancelled()"
    );

    let cancel_started = tokio::time::Instant::now();
    ctrl.cancel();
    tokio::time::timeout(Duration::from_secs(2), waiter)
        .await
        .expect("cancel() must wake JobControl::cancelled() promptly")
        .expect("waiter task should not panic");
    assert_eq!(
        cancel_started.elapsed(),
        Duration::ZERO,
        "cancel() must wake JobControl::cancelled() without waiting on timers"
    );
    assert!(ctrl.is_cancelled());
}

#[tokio::test]
async fn test_emit_log_buffered_writer_persists_and_rotates() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let data_dir = tmp_dir.join("data");
    let log_dir = tmp_dir.join("logs");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = Database::open(&data_dir.join("log.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = true;
    cfg.logging.log_dir = log_dir.to_string_lossy().to_string();
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    let mut rx = coord.log_tx.subscribe();
    coord.emit_log("INFO", "BufferedTest", "line-one");
    coord.emit_log("WARN", "BufferedTest", "line-two");

    // In-memory ring and broadcast are updated immediately
    let ring = coord.get_buffered_logs();
    assert_eq!(ring.len(), 2);
    assert_eq!(rx.recv().await.unwrap().message, "line-one");
    assert_eq!(rx.recv().await.unwrap().message, "line-two");

    // Background writer flushes lines to daily log file asynchronously
    let today_file = log_dir.join(format!("strmflow-{}.log", Utc::now().format("%Y-%m-%d")));
    let mut content = String::new();
    for _ in 0..40 {
        if let Ok(s) = std::fs::read_to_string(&today_file) {
            if s.contains("line-one") && s.contains("line-two") {
                content = s;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        content.contains("line-one"),
        "expected line-one in {}",
        content
    );
    assert!(
        content.contains("line-two"),
        "expected line-two in {}",
        content
    );

    // Verify date rotation in write_log_entry_buffered
    let rot_dir = tmp_dir.join("rot_logs");
    let mut state = None;
    crate::logging::write_log_entry_buffered(
        &mut state,
        &LogWriteEntry {
            log_dir: rot_dir.clone(),
            date: "2026-01-01".into(),
            line: "day1-msg".into(),
            max_size_bytes: 0,
        },
    );
    crate::logging::write_log_entry_buffered(
        &mut state,
        &LogWriteEntry {
            log_dir: rot_dir.clone(),
            date: "2026-01-02".into(),
            line: "day2-msg".into(),
            max_size_bytes: 0,
        },
    );
    if let Some(mut w) = state.take() {
        w.flush().unwrap();
    }
    assert!(
        std::fs::read_to_string(rot_dir.join("strmflow-2026-01-01.log"))
            .unwrap()
            .contains("day1-msg")
    );
    assert!(
        std::fs::read_to_string(rot_dir.join("strmflow-2026-01-02.log"))
            .unwrap()
            .contains("day2-msg")
    );

    // Verify FlushAndClose drops the open file handle so deleting today's log file
    // allows subsequent logs to recreate and write to today's file cleanly.
    coord.flush_and_close_log_writer().await;
    std::fs::remove_file(&today_file).unwrap();
    assert!(!today_file.exists());

    coord.emit_log("INFO", "BufferedTest", "after-clear-line");
    let mut after_clear = String::new();
    for _ in 0..40 {
        if let Ok(s) = std::fs::read_to_string(&today_file) {
            if s.contains("after-clear-line") {
                after_clear = s;
                break;
            }
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    assert!(
        after_clear.contains("after-clear-line"),
        "expected recreated log file to contain after-clear-line, got: {}",
        after_clear
    );

    // Verify explicit shutdown flushes pending logs and exits even while another clone exists
    let _detached_clone = coord.clone();
    coord.emit_log("INFO", "BufferedTest", "before-shutdown-line");
    coord.shutdown_log_writer().await;
    let final_content = std::fs::read_to_string(&today_file).unwrap();
    assert!(
        final_content.contains("before-shutdown-line"),
        "expected shutdown flush to persist before-shutdown-line, got: {}",
        final_content
    );
    assert!(coord.log_writer.is_stopped());
}

#[test]
fn test_emit_log_warns_once_per_config_revision_on_invalid_log_dir() {
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    struct CaptureWriter(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for CaptureWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
        type Writer = CaptureWriter;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let data_dir = tmp.path().join("data");
    let allowed_dir = tmp.path().join("allowed");
    let outside_a = tmp.path().join("outside_a");
    let outside_b = tmp.path().join("outside_b");
    std::fs::create_dir_all(&data_dir).unwrap();
    std::fs::create_dir_all(&allowed_dir).unwrap();
    std::fs::create_dir_all(&outside_a).unwrap();
    std::fs::create_dir_all(&outside_b).unwrap();

    let db = Database::open(&data_dir.join("warn_once.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = true;
    cfg.logging.log_dir = outside_a.to_string_lossy().to_string();
    db.blocking().save_config(&cfg).unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_allowed_local_roots(vec![allowed_dir]);

    let buf = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("info"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );

    tracing::subscriber::with_default(subscriber, || {
        for i in 0..5 {
            coord.emit_log("INFO", "WarnOnceTest", format!("msg-a-{}", i));
        }
        let first_output = String::from_utf8(buf.0.lock().clone()).unwrap();
        let first_warn_count = first_output
            .matches(
                "Skipping disk log write because logging.log_dir failed confinement validation",
            )
            .count();
        assert_eq!(
            first_warn_count, 1,
            "expected confinement warning to be logged exactly once for the first config revision"
        );

        let mut next_logging = coord.logging_config();
        next_logging.log_dir = outside_b.to_string_lossy().to_string();
        coord.update_logging_config(next_logging);

        for i in 0..3 {
            coord.emit_log("INFO", "WarnOnceTest", format!("msg-b-{}", i));
        }
        let second_output = String::from_utf8(buf.0.lock().clone()).unwrap();
        let second_warn_count = second_output
            .matches(
                "Skipping disk log write because logging.log_dir failed confinement validation",
            )
            .count();
        assert_eq!(
            second_warn_count, 2,
            "expected confinement warning to be logged once again after config update"
        );
    });
}

#[test]
fn test_emit_log_dispatches_matching_tracing_levels_and_structured_fields() {
    use tracing_subscriber::layer::SubscriberExt;

    #[derive(Clone, Default)]
    struct CaptureWriter(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for CaptureWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for CaptureWriter {
        type Writer = CaptureWriter;
        fn make_writer(&'a self) -> Self::Writer {
            self.clone()
        }
    }

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emit_levels.db")).unwrap();
    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_level = "debug".to_string();
    db.blocking().save_config(&cfg).unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let buf = CaptureWriter::default();
    let subscriber = tracing_subscriber::registry()
        .with(tracing_subscriber::EnvFilter::new("debug"))
        .with(
            tracing_subscriber::fmt::layer()
                .json()
                .with_writer(buf.clone()),
        );

    tracing::subscriber::with_default(subscriber, || {
        coord.emit_log("ERROR", "SyncErr", "err-msg");
        coord.emit_log("WARN", "SyncWarn", "warn-msg");
        coord.emit_log("INFO", "SyncInfo", "info-msg");
        coord.emit_log("SUCCESS", "SyncOk", "success-msg");
        coord.emit_log("DEBUG", "SyncDbg", "debug-msg");
    });

    let output = String::from_utf8(buf.0.lock().clone()).unwrap();
    let records: Vec<serde_json::Value> = output
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).expect("each log line must be valid JSON"))
        .collect();
    assert_eq!(
        records.len(),
        5,
        "expected 5 tracing records, got: {}",
        output
    );

    let expected = [
        ("ERROR", "ERROR", "SyncErr", "err-msg"),
        ("WARN", "WARN", "SyncWarn", "warn-msg"),
        ("INFO", "INFO", "SyncInfo", "info-msg"),
        ("INFO", "SUCCESS", "SyncOk", "success-msg"),
        ("DEBUG", "DEBUG", "SyncDbg", "debug-msg"),
    ];
    for (rec, (tr_lvl, ev_lvl, scope, msg)) in records.iter().zip(expected.iter()) {
        assert_eq!(rec["level"].as_str(), Some(*tr_lvl));
        assert_eq!(rec["fields"]["event_level"].as_str(), Some(*ev_lvl));
        assert_eq!(rec["fields"]["scope"].as_str(), Some(*scope));
        assert!(rec["fields"]["event_id"].as_u64().is_some());
        assert_eq!(rec["fields"]["message"].as_str(), Some(*msg));
    }
}

#[tokio::test]
async fn test_shutdown_drain_cancels_active_jobs_and_waits_for_workflows() {
    let tmp = tempfile::TempDir::new().unwrap();
    let db = Database::open(&tmp.path().join("drain_test.db")).unwrap();
    let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
    let dispatcher = IntegrationDispatcher::new().unwrap();
    let coord = SyncCoordinator::new(db, gdrive, dispatcher);

    // 1. Cooperative cancellation + workflow completion drains cleanly before timeout.
    let guard = coord.begin_job("task_sync", "t1", "Task 1", "Sync", "Running");
    let ctrl = guard.control();
    assert!(coord.try_mark_workflow_running("wf-drain-1"));
    assert!(coord.has_active_work());

    let coord_bg = coord.clone();
    let worker = tokio::spawn(async move {
        ctrl.cancelled().await;
        drop(guard);
        coord_bg.unmark_workflow_running("wf-drain-1");
    });

    let drained = coord.shutdown_drain(Duration::from_secs(2)).await;
    assert!(
        drained,
        "shutdown_drain should succeed once cooperative worker exits"
    );
    assert!(!coord.has_active_work());
    worker.await.unwrap();

    // 2. If a job refuses to exit, shutdown_drain returns false after bounded timeout.
    let _stuck_guard = coord.begin_job("task_sync", "t2", "Task 2", "Sync", "Stuck");
    assert!(coord.has_active_work());
    let drained_stuck = coord.shutdown_drain(Duration::from_millis(50)).await;
    assert!(
        !drained_stuck,
        "shutdown_drain must respect bounded timeout when a job does not exit"
    );
    assert!(
        _stuck_guard.control().is_cancelled(),
        "stuck job should still have been signalled for cancellation"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_unified_job_state_concurrent_stress_no_deadlock_or_orphans() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    // Silence noisy log output during high-frequency stress test.
    let mut cfg = db.load_config().unwrap();
    cfg.logging.log_level = "quiet".into();
    db.save_config(&cfg).await.unwrap();

    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let done = Arc::new(AtomicBool::new(false));
    let barrier = Arc::new(tokio::sync::Barrier::new(10));

    // 4 job-lifecycle worker tasks: begin_job, update progress, and drop ActiveJobGuard rapidly.
    let mut workers = Vec::new();
    for w in 0..4usize {
        let c = coord.clone();
        let b = barrier.clone();
        workers.push(tokio::spawn(async move {
            b.wait().await;
            for i in 0..80usize {
                let target = format!("drv_{}_{}", w, i % 4);
                let guard = c.begin_job("tree_pull", &target, &target, "拉取", "init");
                let jid = guard.id().to_string();
                c.update_job_progress(&jid, "step1", i, Some(100));
                if i % 3 == 0 {
                    let _ = c.pause_job(&jid);
                    let _ = c.resume_job(&jid);
                }
                if i % 5 == 0 {
                    let _ = c.cancel_job(&jid);
                }
                tokio::task::yield_now().await;
                drop(guard);
            }
        }));
    }

    // 4 controller tasks: concurrently list_active_jobs and call pause/resume/cancel on observed IDs.
    let mut controllers = Vec::new();
    for t in 0..4usize {
        let c = coord.clone();
        let b = barrier.clone();
        let done_flag = done.clone();
        controllers.push(tokio::spawn(async move {
            b.wait().await;
            while !done_flag.load(Ordering::Acquire) {
                let active = c.list_active_jobs();
                for job in active {
                    let _ = c.get_job_control(&job.id);
                    match t % 3 {
                        0 => {
                            let _ = c.pause_job(&job.id);
                        }
                        1 => {
                            let _ = c.resume_job(&job.id);
                        }
                        _ => {
                            let _ = c.cancel_job(&job.id);
                        }
                    }
                }
                tokio::task::yield_now().await;
            }
        }));
    }

    // 2 pure-reader tasks continuously listing active jobs and checking invariants.
    let mut readers = Vec::new();
    for _ in 0..2usize {
        let c = coord.clone();
        let b = barrier.clone();
        let done_flag = done.clone();
        readers.push(tokio::spawn(async move {
            b.wait().await;
            while !done_flag.load(Ordering::Acquire) {
                let _ = c.list_active_jobs();
                let _ = c.has_active_job("tree_pull", "drv_0_0");
                tokio::task::yield_now().await;
            }
        }));
    }

    tokio::time::timeout(Duration::from_secs(10), async {
        for w in workers {
            w.await.unwrap();
        }
        done.store(true, Ordering::Release);
        for ctrl in controllers {
            ctrl.await.unwrap();
        }
        for r in readers {
            r.await.unwrap();
        }
    })
    .await
    .expect("concurrent job state stress test must not deadlock");

    assert!(
        coord.list_active_jobs().is_empty(),
        "no active jobs may remain after all ActiveJobGuards drop"
    );
    assert!(
        coord.active_jobs.lock().controls.is_empty(),
        "no orphaned JobControl entries may remain after all ActiveJobGuards drop"
    );
}

#[tokio::test]
async fn test_log_level_override_blocks_reloads_and_controls_emit_log_quiet_mode() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let data_dir = tmp_dir.join("data");
    std::fs::create_dir_all(&data_dir).unwrap();
    let db = Database::open(&data_dir.join("log.db")).unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.logging.log_level = "quiet".to_string();
    db.save_config(&cfg).await.unwrap();

    let reloaded: Arc<parking_lot::Mutex<Vec<String>>> =
        Arc::new(parking_lot::Mutex::new(Vec::new()));
    let reloaded_clone = Arc::clone(&reloaded);
    let reloader: crate::logging::LogFilterReloader = Arc::new(move |filter| {
        reloaded_clone.lock().push(filter.to_string());
        Ok(())
    });

    // Active "debug" override blocks reloads while still saving LoggingConfig,
    // and overrides SQLite "quiet" in emit_log so INFO/DEBUG are not suppressed.
    let coord_debug = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_log_filter_reloader(reloader.clone())
    .with_log_level_override("debug");

    coord_debug.emit_log("INFO", "OverrideTest", "info-visible-under-debug-override");
    coord_debug.emit_log(
        "DEBUG",
        "OverrideTest",
        "debug-visible-under-debug-override",
    );
    let msgs: Vec<String> = coord_debug
        .get_buffered_logs()
        .into_iter()
        .map(|ev| ev.message)
        .collect();
    assert_eq!(
        msgs,
        vec![
            "info-visible-under-debug-override".to_string(),
            "debug-visible-under-debug-override".to_string()
        ]
    );

    let mut next_logging = cfg.logging.clone();
    next_logging.log_level = "error".to_string();
    next_logging.retention_days = 21;
    coord_debug.update_logging_config(next_logging);
    coord_debug.reload_log_level("trace");
    assert_eq!(coord_debug.logging_config().log_level, "error");
    assert_eq!(coord_debug.logging_config().retention_days, 21);
    assert!(
        reloaded.lock().is_empty(),
        "startup override must block EnvFilter reloads"
    );

    // Active "quiet" override suppresses INFO/DEBUG even when SQLite is "info",
    // while preserving WARN, WARNING, and ERROR.
    let mut info_cfg = AppConfig::default();
    info_cfg.logging.log_save_enabled = false;
    info_cfg.logging.log_level = "info".to_string();
    db.save_config(&info_cfg).await.unwrap();

    let coord_quiet = SyncCoordinator::new(
        db.clone(),
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_log_level_override("quiet");

    coord_quiet.emit_log("DEBUG", "QuietTest", "suppressed-debug");
    coord_quiet.emit_log("INFO", "QuietTest", "suppressed-info");
    coord_quiet.emit_log("WARN", "QuietTest", "kept-warn");
    coord_quiet.emit_log("WARNING", "QuietTest", "kept-warning");
    coord_quiet.emit_log("ERROR", "QuietTest", "kept-error");

    let quiet_msgs: Vec<String> = coord_quiet
        .get_buffered_logs()
        .into_iter()
        .map(|ev| ev.message)
        .collect();
    assert_eq!(
        quiet_msgs,
        vec![
            "kept-warn".to_string(),
            "kept-warning".to_string(),
            "kept-error".to_string(),
        ]
    );

    // Without override, SQLite "quiet" suppresses INFO/DEBUG and keeps WARN/WARNING/ERROR.
    let mut sqlite_quiet_cfg = AppConfig::default();
    sqlite_quiet_cfg.logging.log_save_enabled = false;
    sqlite_quiet_cfg.logging.log_level = "quiet".to_string();
    db.save_config(&sqlite_quiet_cfg).await.unwrap();

    let coord_sqlite_quiet = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );
    coord_sqlite_quiet.emit_log("INFO", "SqliteQuiet", "suppressed-info");
    coord_sqlite_quiet.emit_log("WARNING", "SqliteQuiet", "kept-warning");
    let sqlite_msgs: Vec<String> = coord_sqlite_quiet
        .get_buffered_logs()
        .into_iter()
        .map(|ev| ev.message)
        .collect();
    assert_eq!(sqlite_msgs, vec!["kept-warning".to_string()]);

    coord_debug.shutdown_log_writer().await;
    coord_quiet.shutdown_log_writer().await;
    coord_sqlite_quiet.shutdown_log_writer().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn test_try_begin_unique_job_concurrent_and_shutdown_rejection() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("unique.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx);

    let inc_guard = coord.begin_job("drive_inc", "drv_inc", "Drive Inc", "增量同步", "running");
    let active_inc = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == inc_guard.id())
        .expect("drive_inc job should be listed");
    assert!(
        active_inc.can_cancel,
        "drive_inc active jobs must support manual cancellation"
    );
    coord.cancel_job(inc_guard.id()).unwrap();
    assert!(inc_guard.control().is_cancelled());
    drop(inc_guard);

    let barrier = Arc::new(tokio::sync::Barrier::new(16));
    let mut handles = Vec::with_capacity(16);
    for _ in 0..16 {
        let c = coord.clone();
        let b = Arc::clone(&barrier);
        handles.push(tokio::spawn(async move {
            b.wait().await;
            c.try_begin_unique_job("tree_pull", "drv_atomic", "Drive Atomic", "拉取", "init")
        }));
    }

    let mut guards = Vec::new();
    for h in handles {
        if let Some(g) = h.await.unwrap() {
            guards.push(g);
        }
    }
    assert_eq!(
        guards.len(),
        1,
        "only one concurrent caller may reserve a unique (kind, target_id) job"
    );
    assert_eq!(coord.list_active_jobs().len(), 1);
    assert!(coord
        .try_begin_unique_job("tree_pull", "drv_atomic", "Drive Atomic", "拉取", "init")
        .is_none());

    drop(guards);
    assert!(coord.list_active_jobs().is_empty());

    let shutdown_ctrl = coord.shutdown_linked_control();
    assert!(
        coord.list_active_jobs().is_empty(),
        "shutdown-linked control must not register an ActiveJob banner"
    );
    assert!(!shutdown_ctrl.control().is_cancelled());

    let _ = shutdown_tx.send(true);
    tokio::time::timeout(Duration::from_secs(2), shutdown_ctrl.control().cancelled())
        .await
        .expect("shutdown_linked_control must cancel promptly when shutdown_rx becomes true");
    assert!(
        coord
            .try_begin_unique_job("tree_pull", "drv_after_shutdown", "Drive", "拉取", "init")
            .is_none(),
        "try_begin_unique_job must reject new jobs during shutdown"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_sa_cleanup_job_supports_pause_resume_and_cancel() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let tmp_dir = _tmp_dir_guard.path().to_path_buf();
    let db = Database::open(&tmp_dir.join("test.db")).unwrap();
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    );

    let guard = coord.begin_job(
        "sa_cleanup",
        "pool_1",
        "SA Cleanup Test",
        "SA Cleanup",
        "running",
    );
    let ctrl = guard.control();

    let jobs = coord.list_active_jobs();
    let job = jobs.iter().find(|j| j.id == guard.id()).unwrap();
    assert_eq!(job.kind, "sa_cleanup");
    assert!(job.can_pause, "sa_cleanup should allow pause");
    assert!(job.can_cancel, "sa_cleanup should allow cancel");
    assert_eq!(job.state, "running");

    coord.pause_job(guard.id()).unwrap();
    assert!(ctrl.is_paused());
    assert!(!ctrl.is_cancelled());
    let paused_job = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == guard.id())
        .unwrap();
    assert_eq!(paused_job.state, "paused");

    coord.resume_job(guard.id()).unwrap();
    assert!(!ctrl.is_paused());
    assert!(!ctrl.is_cancelled());
    let resumed_job = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == guard.id())
        .unwrap();
    assert_eq!(resumed_job.state, "running");

    coord.cancel_job(guard.id()).unwrap();
    assert!(ctrl.is_cancelled());
    let cancelling_job = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == guard.id())
        .unwrap();
    assert_eq!(cancelling_job.state, "cancelling");

    drop(guard);
    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_begin_job_links_to_shutdown_rx_before_and_after_shutdown() {
    let _tmp_dir_guard = tempfile::TempDir::new().unwrap();
    let db = Database::open(&_tmp_dir_guard.path().join("begin_job_shutdown.db")).unwrap();
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let coord = SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 4.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
    .with_shutdown_rx(shutdown_rx);

    let active_guard = coord.begin_job("workflow", "wf_1", "WF 1", "Workflow", "running");
    assert!(!active_guard.control().is_cancelled());

    // Firing shutdown_tx must cancel the begin_job control cooperatively without calling cancel_all_active_jobs.
    shutdown_tx.send(true).unwrap();
    tokio::time::timeout(Duration::from_secs(2), active_guard.control().cancelled())
        .await
        .expect("begin_job control must cancel promptly when shutdown_tx fires");
    drop(active_guard);

    // Entering begin_job after shutdown_tx fired must return an immediately cancelled JobControl.
    let late_guard = coord.begin_job("workflow", "wf_2", "WF 2", "Workflow", "running");
    assert!(late_guard.control().is_cancelled());
    let late_job = coord
        .list_active_jobs()
        .into_iter()
        .find(|j| j.id == late_guard.id())
        .expect("late job should be registered until guard drops");
    assert_eq!(late_job.state, "cancelling");

    drop(late_guard);
    coord.shutdown_log_writer().await;
}
