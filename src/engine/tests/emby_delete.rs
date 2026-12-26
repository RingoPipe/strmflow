use super::*;
use crate::db::Database;
use crate::engine::emby_delete::{BoundedWait, EmbyBreakerScope, EMBY_DEFAULT_ROOT_TASK_ID};
use crate::gdrive::GoogleDriveHub;
use crate::integrations::IntegrationDispatcher;
use std::time::Duration;

fn make_emby_test_coord(db: Database) -> SyncCoordinator {
    SyncCoordinator::new(
        db,
        GoogleDriveHub::new("", 10.0).unwrap(),
        IntegrationDispatcher::new().unwrap(),
    )
}

#[tokio::test]
async fn test_emby_delete_fails_closed_on_list_tasks_sqlite_error() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("emby_list_tasks_err.db");
    let db = Database::open(&db_path).unwrap();

    let default_root = tmp.path().join("default_strm");
    std::fs::create_dir_all(&default_root).unwrap();
    let target_strm = default_root.join("Movie.strm");
    std::fs::write(&target_strm, "/mnt/Movie.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.strm_defaults.default_strm_output_root = default_root.to_string_lossy().to_string();
    db.save_config(&cfg).await.unwrap();

    let coord = make_emby_test_coord(db.clone());
    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn.execute_batch("DROP TABLE sync_tasks;").unwrap();
    }

    let err = coord
        .handle_emby_strm_delete(&cfg, &target_strm, &coord.blocking_fs_semaphore())
        .await
        .expect_err("list_tasks SQLite error must fail closed");
    assert!(
        err.to_string().contains("no such table") || !err.to_string().is_empty(),
        "expected SQLite error propagation, got: {}",
        err
    );
    assert!(
        target_strm.exists(),
        "target STRM must remain untouched when list_tasks fails"
    );
    let has_warn_log = coord
        .log_ring
        .lock()
        .iter()
        .any(|entry| entry.level == "WARN" && entry.scope == "DeleteGuard");
    assert!(
        has_warn_log,
        "list_tasks failure must emit a WARN DeleteGuard log"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_delete_fails_closed_on_delete_ledger_sqlite_error() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("emby_ledger_err.db");
    let db = Database::open(&db_path).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let target_strm = strm_root.join("Show.strm");
    std::fs::write(&target_strm, "/mnt/Show.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_ledger_err", &strm_root, tmp.path());
    task.id = "task_ledger_err".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 5;
    db.upsert_task(&task).await.unwrap();

    let coord = make_emby_test_coord(db.clone());
    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn
            .execute_batch("DROP TABLE task_delete_events;")
            .unwrap();
    }

    let err = coord
        .handle_emby_strm_delete(&cfg, &target_strm, &coord.blocking_fs_semaphore())
        .await
        .expect_err("task_delete_events SQLite error must fail closed");
    assert!(!err.to_string().is_empty());
    assert!(
        target_strm.exists(),
        "target STRM must remain untouched when task_delete_events read fails"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_delete_persists_window_count_across_restart() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("emby_restart_budget.db");
    let db = Database::open(&db_path).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let ep1 = strm_root.join("Ep01.strm");
    let ep2 = strm_root.join("Ep02.strm");
    let ep3 = strm_root.join("Ep03.strm");
    std::fs::write(&ep1, "/mnt/Ep01.mkv").unwrap();
    std::fs::write(&ep2, "/mnt/Ep02.mkv").unwrap();
    std::fs::write(&ep3, "/mnt/Ep03.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_restart", &strm_root, tmp.path());
    task.id = "task_restart_budget".into();
    task.name = "RestartBudgetTask".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 2;
    task.max_delete_ratio = 0.9;
    db.upsert_task(&task).await.unwrap();

    let coord_before = make_emby_test_coord(db.clone());
    assert!(matches!(
        coord_before
            .handle_emby_strm_delete(&cfg, &ep1, &coord_before.blocking_fs_semaphore())
            .await
            .unwrap(),
        EmbyDeleteOutcome::Deleted(_)
    ));
    assert!(matches!(
        coord_before
            .handle_emby_strm_delete(&cfg, &ep2, &coord_before.blocking_fs_semaphore())
            .await
            .unwrap(),
        EmbyDeleteOutcome::Deleted(_)
    ));
    assert_eq!(
        coord_before
            .recent_task_delete_count(&task.id)
            .await
            .unwrap(),
        2
    );
    coord_before.shutdown_log_writer().await;

    // Simulate process restart by constructing a fresh coordinator on the same SQLite database.
    let db_reopened = Database::open(&db_path).unwrap();
    let coord_after = make_emby_test_coord(db_reopened.clone());
    let outcome = coord_after
        .handle_emby_strm_delete(&cfg, &ep3, &coord_after.blocking_fs_semaphore())
        .await
        .unwrap();
    assert!(
        matches!(outcome, EmbyDeleteOutcome::CircuitBreakerTriggered { .. }),
        "third delete after restart must still trip circuit breaker, got: {:?}",
        outcome
    );
    assert!(ep3.exists(), "blocked STRM must not be deleted");
    let pending = db_reopened.list_pending_approvals().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].task_id, task.id);

    coord_after.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_delete_shares_sqlite_budget_with_sync_deletes() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_shared_budget.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let ep1 = strm_root.join("Ep01.strm");
    let ep2 = strm_root.join("Ep02.strm");
    std::fs::write(&ep1, "/mnt/Ep01.mkv").unwrap();
    std::fs::write(&ep2, "/mnt/Ep02.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_shared", &strm_root, tmp.path());
    task.id = "task_shared_budget".into();
    task.name = "SharedBudgetTask".into();
    task.circuit_breaker_enabled = true;
    task.max_delete_count = 3;
    task.max_delete_ratio = 0.9;
    db.upsert_task(&task).await.unwrap();

    let coord = make_emby_test_coord(db.clone());
    coord.record_task_deletes(&task.id, 2).await.unwrap();

    let out1 = coord
        .handle_emby_strm_delete(&cfg, &ep1, &coord.blocking_fs_semaphore())
        .await
        .unwrap();
    assert!(matches!(out1, EmbyDeleteOutcome::Deleted(_)));
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 3);

    let out2 = coord
        .handle_emby_strm_delete(&cfg, &ep2, &coord.blocking_fs_semaphore())
        .await
        .unwrap();
    assert!(
        matches!(out2, EmbyDeleteOutcome::CircuitBreakerTriggered { .. }),
        "combined sync + Emby deletes exceeding max_delete_count must trip breaker"
    );
    assert!(ep2.exists());

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_default_root_circuit_breaker_coalesces_and_approves_with_subtitle_protection() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_default_root_breaker.db")).unwrap();

    let default_root = tmp.path().join("default_strm");
    let outside_root = tmp.path().join("outside");
    std::fs::create_dir_all(&default_root).unwrap();
    std::fs::create_dir_all(&outside_root).unwrap();

    for i in 1..=20 {
        let p = default_root.join(format!("Ep{:02}.strm", i));
        std::fs::write(&p, format!("/mnt/Ep{:02}.mkv", i)).unwrap();
    }
    let ep20_strm = default_root.join("Ep20.strm");
    let ep20_nfo = default_root.join("Ep20.nfo");
    let ep20_srt = default_root.join("Ep20.zh.srt");
    let outside_strm = outside_root.join("Outside.strm");
    std::fs::write(&ep20_nfo, "<episodedetails/>").unwrap();
    std::fs::write(&ep20_srt, "1\n00:00:01,000 --> 00:00:02,000\nhello\n").unwrap();
    std::fs::write(&outside_strm, "/mnt/Outside.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    cfg.strm_defaults.default_strm_output_root = default_root.to_string_lossy().to_string();
    cfg.strm_defaults.default_circuit_breaker_enabled = true;
    db.save_config(&cfg).await.unwrap();

    let coord = make_emby_test_coord(db.clone());
    for i in 1..=19 {
        let p = default_root.join(format!("Ep{:02}.strm", i));
        let out = coord
            .handle_emby_strm_delete(&cfg, &p, &coord.blocking_fs_semaphore())
            .await
            .unwrap();
        assert!(matches!(out, EmbyDeleteOutcome::Deleted(_)));
    }
    assert_eq!(
        coord
            .recent_task_delete_count(EMBY_DEFAULT_ROOT_TASK_ID)
            .await
            .unwrap(),
        19
    );

    // The 20th delete wipes out all 20 STRMs under default_strm_output_root and trips the breaker.
    let tripped = coord
        .handle_emby_strm_delete(&cfg, &ep20_strm, &coord.blocking_fs_semaphore())
        .await
        .unwrap();
    let batch_id = match tripped {
        EmbyDeleteOutcome::CircuitBreakerTriggered { batch_id, .. } => batch_id,
        other => panic!("expected default-root breaker trigger, got: {:?}", other),
    };
    assert!(ep20_strm.exists());

    // A second blocked webhook under default_strm_output_root coalesces into the same batch.
    let ep21_strm = default_root.join("Ep21.strm");
    std::fs::write(&ep21_strm, "/mnt/Ep21.mkv").unwrap();
    coord
        .record_task_deletes(EMBY_DEFAULT_ROOT_TASK_ID, DEFAULT_MAX_DELETE_COUNT)
        .await
        .unwrap();
    let tripped2 = coord
        .handle_emby_strm_delete(&cfg, &ep21_strm, &coord.blocking_fs_semaphore())
        .await
        .unwrap();
    match tripped2 {
        EmbyDeleteOutcome::CircuitBreakerTriggered {
            batch_id: batch_id_2,
            ..
        } => assert_eq!(batch_id_2, batch_id),
        other => panic!("expected coalesced default-root batch, got: {:?}", other),
    }

    let pending = db.list_pending_approvals().await.unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].task_id, EMBY_DEFAULT_ROOT_TASK_ID);
    assert_eq!(pending[0].delete_strm_paths.len(), 2);

    // Hold strm_dir_locks on default_strm_output_root to confirm approval acquires the lock.
    let held_guard = coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&default_root), None)
        .await
        .unwrap();
    let coord_bg = coord.clone();
    let batch_id_bg = batch_id.clone();
    let mut approve_handle =
        tokio::spawn(async move { coord_bg.approve_pending_batch(&batch_id_bg).await });
    assert!(
        tokio::time::timeout(Duration::from_millis(80), &mut approve_handle)
            .await
            .is_err(),
        "default-root approval must wait while strm_dir_locks is held"
    );
    drop(held_guard);

    let stats = tokio::time::timeout(Duration::from_secs(5), approve_handle)
        .await
        .expect("default-root approval must finish after lock release")
        .unwrap()
        .unwrap();
    assert_eq!(stats.strm_deleted, 2);
    assert!(!ep20_strm.exists());
    assert!(!ep21_strm.exists());
    assert!(!ep20_nfo.exists(), "paired .nfo should be GC'd on approval");
    assert!(
        ep20_srt.exists(),
        "default-root approval must preserve paired subtitles"
    );
    assert!(outside_strm.exists());
    assert!(db.get_pending_approval(&batch_id).await.unwrap().is_none());

    coord.shutdown_log_writer().await;
}

#[cfg(unix)]
struct RestoreDirModeGuard {
    path: std::path::PathBuf,
    mode: u32,
}

#[cfg(unix)]
impl Drop for RestoreDirModeGuard {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(self.mode));
    }
}

#[cfg(unix)]
#[tokio::test]
async fn test_emby_delete_returns_io_error_on_remove_file_permission_denied() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_remove_io_err.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    let movie_dir = strm_root.join("Movie");
    std::fs::create_dir_all(&movie_dir).unwrap();
    let target_strm = movie_dir.join("ReadOnly.strm");
    std::fs::write(&target_strm, "/mnt/Movie/ReadOnly.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_io_err", &strm_root, tmp.path());
    task.id = "task_io_err".into();
    db.upsert_task(&task).await.unwrap();

    let coord = make_emby_test_coord(db.clone());
    // Make the parent directory read+execute only so metadata checks pass while remove_file fails.
    std::fs::set_permissions(&movie_dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    let _restore = RestoreDirModeGuard {
        path: movie_dir.clone(),
        mode: 0o755,
    };

    let outcome = coord
        .handle_emby_strm_delete(&cfg, &target_strm, &coord.blocking_fs_semaphore())
        .await
        .unwrap();
    assert!(
        matches!(
            outcome,
            EmbyDeleteOutcome::IoError {
                operation: "remove_file",
                ..
            }
        ),
        "remove_file permission error must return IoError instead of NotFound, got: {:?}",
        outcome
    );
    assert!(target_strm.exists());
    assert_eq!(coord.recent_task_delete_count(&task.id).await.unwrap(), 0);
    let has_warn_log = coord
        .log_ring
        .lock()
        .iter()
        .any(|entry| entry.level == "WARN" && entry.scope == "DeleteGuard");
    assert!(
        has_warn_log,
        "remove_file I/O error must emit a WARN DeleteGuard log"
    );

    coord.shutdown_log_writer().await;
}

#[cfg(unix)]
#[tokio::test]
async fn test_emby_delete_returns_io_error_on_symlink_metadata_permission_denied() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_meta_io_err.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    let blocked_dir = strm_root.join("Locked");
    std::fs::create_dir_all(&blocked_dir).unwrap();
    let target_strm = blocked_dir.join("Secret.strm");
    std::fs::write(&target_strm, "/mnt/Locked/Secret.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_meta_io_err", &strm_root, tmp.path());
    task.id = "task_meta_io_err".into();
    db.upsert_task(&task).await.unwrap();

    let coord = make_emby_test_coord(db.clone());
    std::fs::set_permissions(&blocked_dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let _restore = RestoreDirModeGuard {
        path: blocked_dir.clone(),
        mode: 0o755,
    };

    let outcome = coord
        .handle_emby_strm_delete(&cfg, &target_strm, &coord.blocking_fs_semaphore())
        .await
        .unwrap();
    assert!(
        matches!(
            outcome,
            EmbyDeleteOutcome::IoError {
                operation: "symlink_metadata",
                ..
            }
        ),
        "symlink_metadata permission error must return IoError instead of Rejected, got: {:?}",
        outcome
    );

    coord.shutdown_log_writer().await;
}

#[cfg(unix)]
#[tokio::test]
async fn test_emby_delete_logs_gc_after_strm_deleted_error() {
    use std::os::unix::fs::PermissionsExt;

    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_gc_err.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    let show_dir = strm_root.join("Show");
    std::fs::create_dir_all(&show_dir).unwrap();
    let target_strm = show_dir.join("Ep01.strm");
    let paired_nfo = show_dir.join("Ep01.nfo");
    std::fs::write(&target_strm, "/mnt/Show/Ep01.mkv").unwrap();
    std::fs::write(&paired_nfo, "<episodedetails/>").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_gc_err", &strm_root, tmp.path());
    task.id = "task_gc_err".into();
    task.enable_paired_orphan_gc = true;
    db.upsert_task(&task).await.unwrap();

    let coord = make_emby_test_coord(db.clone());
    // Write+execute without read allows remove_file to succeed while gc_after_strm_deleted read_dir fails.
    std::fs::set_permissions(&show_dir, std::fs::Permissions::from_mode(0o311)).unwrap();
    let _restore = RestoreDirModeGuard {
        path: show_dir.clone(),
        mode: 0o755,
    };

    let outcome = coord
        .handle_emby_strm_delete(&cfg, &target_strm, &coord.blocking_fs_semaphore())
        .await
        .unwrap();
    assert!(
        matches!(outcome, EmbyDeleteOutcome::Deleted(_)),
        "successful remove_file with failed GC must still return Deleted, got: {:?}",
        outcome
    );
    let has_gc_warn = coord.log_ring.lock().iter().any(|entry| {
        entry.level == "WARN"
            && entry.scope == "EmbyDeleteSync"
            && entry.message.contains("关联元数据失败")
    });
    assert!(
        has_gc_warn,
        "gc_after_strm_deleted error must be captured and logged"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_delete_times_out_when_strm_dir_lock_or_semaphore_stalls() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_timeout.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let target_strm = strm_root.join("Stalled.strm");
    std::fs::write(&target_strm, "/mnt/Stalled.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_timeout", &strm_root, tmp.path());
    task.id = "task_timeout".into();
    db.upsert_task(&task).await.unwrap();

    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let coord = make_emby_test_coord(db.clone())
        .with_blocking_fs_semaphore(Arc::clone(&sem))
        .with_blocking_fs_timeouts(Duration::from_millis(60), Duration::from_millis(120));

    let held_lock = coord
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None)
        .await
        .unwrap();
    let lock_outcome = tokio::time::timeout(
        Duration::from_secs(2),
        coord.handle_emby_strm_delete(&cfg, &target_strm, &sem),
    )
    .await
    .expect("directory lock timeout must complete promptly")
    .unwrap();
    assert_eq!(
        lock_outcome,
        EmbyDeleteOutcome::TimedOut {
            stage: "strm_dir_lock"
        }
    );
    assert!(target_strm.exists());
    drop(held_lock);

    let held_permit = Arc::clone(&sem).acquire_owned().await.unwrap();
    let sem_outcome = tokio::time::timeout(
        Duration::from_secs(2),
        coord.handle_emby_strm_delete(&cfg, &target_strm, &sem),
    )
    .await
    .expect("semaphore saturation timeout must complete promptly")
    .unwrap();
    assert_eq!(
        sem_outcome,
        EmbyDeleteOutcome::TimedOut {
            stage: "resolve_target_permit"
        }
    );
    assert!(target_strm.exists());
    drop(held_permit);

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_delete_cancels_promptly_on_shutdown_while_waiting() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_shutdown.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let target_strm = strm_root.join("Shutdown.strm");
    std::fs::write(&target_strm, "/mnt/Shutdown.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_shutdown", &strm_root, tmp.path());
    task.id = "task_shutdown".into();
    db.upsert_task(&task).await.unwrap();

    // Shutdown cancellation while waiting on strm_dir_locks.
    let (shutdown_tx_lock, shutdown_rx_lock) = tokio::sync::watch::channel(false);
    let coord_lock = make_emby_test_coord(db.clone()).with_shutdown_rx(shutdown_rx_lock);
    let held_lock = coord_lock
        .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None)
        .await
        .unwrap();
    let coord_bg = coord_lock.clone();
    let cfg_bg = cfg.clone();
    let target_bg = target_strm.clone();
    let sem_bg = coord_lock.blocking_fs_semaphore();
    let lock_task = tokio::spawn(async move {
        coord_bg
            .handle_emby_strm_delete(&cfg_bg, &target_bg, &sem_bg)
            .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    shutdown_tx_lock.send(true).unwrap();
    let lock_outcome = tokio::time::timeout(Duration::from_secs(1), lock_task)
        .await
        .expect("shutdown must cancel strm_dir_locks wait promptly")
        .unwrap()
        .unwrap();
    assert_eq!(lock_outcome, EmbyDeleteOutcome::ShuttingDown);
    assert!(target_strm.exists());
    drop(held_lock);
    coord_lock.shutdown_log_writer().await;

    // Shutdown cancellation while waiting on blocking_fs_semaphore.
    let (shutdown_tx_sem, shutdown_rx_sem) = tokio::sync::watch::channel(false);
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let coord_sem = make_emby_test_coord(db.clone())
        .with_blocking_fs_semaphore(Arc::clone(&sem))
        .with_shutdown_rx(shutdown_rx_sem);
    let held_permit = Arc::clone(&sem).acquire_owned().await.unwrap();
    let coord_sem_bg = coord_sem.clone();
    let cfg_sem_bg = cfg.clone();
    let target_sem_bg = target_strm.clone();
    let sem_wait_bg = Arc::clone(&sem);
    let sem_task = tokio::spawn(async move {
        coord_sem_bg
            .handle_emby_strm_delete(&cfg_sem_bg, &target_sem_bg, &sem_wait_bg)
            .await
    });
    tokio::time::sleep(Duration::from_millis(40)).await;
    shutdown_tx_sem.send(true).unwrap();
    let sem_outcome = tokio::time::timeout(Duration::from_secs(1), sem_task)
        .await
        .expect("shutdown must cancel blocking_fs_semaphore wait promptly")
        .unwrap()
        .unwrap();
    assert_eq!(sem_outcome, EmbyDeleteOutcome::ShuttingDown);
    assert!(target_strm.exists());
    drop(held_permit);
    coord_sem.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_blocking_retains_permit_and_dir_lock_until_detached_worker_exits() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_permit_lock_retain.db")).unwrap();
    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();

    // Verify timeout path keeps both semaphore permit and StrmDirLockGuard held until worker exits.
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let coord = make_emby_test_coord(db.clone()).with_blocking_fs_semaphore(Arc::clone(&sem));
    let fs_guard = Arc::new(
        coord
            .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None)
            .await
            .unwrap(),
    );
    let worker_guard = Arc::clone(&fs_guard);
    let (started_tx, started_rx) = tokio::sync::oneshot::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel::<()>();

    let res = coord
        .run_emby_blocking_with_timeout(
            &sem,
            Duration::from_millis(60),
            "delete_strm_permit",
            "delete_strm",
            "test blocking timeout",
            move || {
                let _held_guard = worker_guard;
                let _ = started_tx.send(());
                let _ = release_rx.recv();
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        res,
        BoundedWait::Outcome(EmbyDeleteOutcome::TimedOut {
            stage: "delete_strm"
        })
    ));
    let _ = started_rx.await;
    drop(fs_guard);

    assert_eq!(
        sem.available_permits(),
        0,
        "semaphore permit must remain held while detached blocking worker is still running"
    );
    assert!(
        tokio::time::timeout(
            Duration::from_millis(80),
            coord.lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None),
        )
        .await
        .is_err(),
        "strm_dir_locks must remain held while detached delete_strm worker is still running"
    );

    release_tx.send(()).unwrap();
    let reacquired_permit =
        tokio::time::timeout(Duration::from_secs(2), Arc::clone(&sem).acquire_owned())
            .await
            .expect("semaphore permit must be released once blocking worker exits")
            .unwrap();
    drop(reacquired_permit);
    let reacquired_lock = tokio::time::timeout(
        Duration::from_secs(2),
        coord.lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None),
    )
    .await
    .expect("strm_dir_locks must be released once blocking worker exits")
    .unwrap();
    drop(reacquired_lock);
    coord.shutdown_log_writer().await;

    // Verify shutdown path also retains permit and dir lock until detached worker exits.
    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let sem2 = Arc::new(tokio::sync::Semaphore::new(1));
    let coord2 = make_emby_test_coord(db.clone())
        .with_blocking_fs_semaphore(Arc::clone(&sem2))
        .with_shutdown_rx(shutdown_rx);
    let fs_guard2 = Arc::new(
        coord2
            .lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None)
            .await
            .unwrap(),
    );
    let worker_guard2 = Arc::clone(&fs_guard2);
    let (started_tx2, started_rx2) = tokio::sync::oneshot::channel();
    let (release_tx2, release_rx2) = std::sync::mpsc::channel::<()>();

    let coord2_bg = coord2.clone();
    let sem2_bg = Arc::clone(&sem2);
    let handle = tokio::spawn(async move {
        coord2_bg
            .run_emby_blocking_with_timeout(
                &sem2_bg,
                Duration::from_secs(5),
                "circuit_breaker_scan_permit",
                "circuit_breaker_scan",
                "test blocking shutdown",
                move || {
                    let _held_guard = worker_guard2;
                    let _ = started_tx2.send(());
                    let _ = release_rx2.recv();
                },
            )
            .await
            .unwrap()
    });
    started_rx2.await.unwrap();
    shutdown_tx.send(true).unwrap();
    let res2 = tokio::time::timeout(Duration::from_secs(1), handle)
        .await
        .expect("shutdown must cancel awaiting blocking task promptly")
        .unwrap();
    assert!(matches!(
        res2,
        BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown)
    ));
    drop(fs_guard2);

    assert_eq!(
        sem2.available_permits(),
        0,
        "semaphore permit must remain held after shutdown until detached worker exits"
    );
    assert!(
        tokio::time::timeout(
            Duration::from_millis(80),
            coord2.lock_for_strm_dirs_cancellable(std::slice::from_ref(&strm_root), None),
        )
        .await
        .is_err(),
        "strm_dir_locks must remain held after shutdown until detached worker exits"
    );

    release_tx2.send(()).unwrap();
    let reacquired_permit2 =
        tokio::time::timeout(Duration::from_secs(2), Arc::clone(&sem2).acquire_owned())
            .await
            .expect("semaphore permit must be released once blocking worker exits")
            .unwrap();
    drop(reacquired_permit2);
    coord2.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_circuit_breaker_scan_uses_bulk_timeout_instead_of_interactive_timeout() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_bulk_timeout.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    for i in 1..=5 {
        let p = strm_root.join(format!("Ep{:02}.strm", i));
        std::fs::write(&p, format!("/mnt/Ep{:02}.mkv", i)).unwrap();
    }
    let target_strm = strm_root.join("Ep01.strm");

    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    // Interactive timeout is shorter than the permit hold duration, while bulk timeout is longer.
    let coord = make_emby_test_coord(db.clone())
        .with_blocking_fs_semaphore(Arc::clone(&sem))
        .with_blocking_fs_timeouts(Duration::from_millis(50), Duration::from_millis(600));

    let held_permit = Arc::clone(&sem).acquire_owned().await.unwrap();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(140)).await;
        drop(held_permit);
    });

    let scope = EmbyBreakerScope {
        task_id: "task_bulk_timeout".to_string(),
        task_name: "BulkTimeoutTask".to_string(),
        circuit_breaker_enabled: true,
        max_delete_count: 10,
        max_delete_ratio: 0.5,
        strm_roots: vec![strm_root.clone()],
    };

    let outcome = tokio::time::timeout(
        Duration::from_secs(2),
        coord.check_emby_circuit_breaker(&scope, &target_strm, &sem),
    )
    .await
    .expect("circuit breaker scan should complete within bulk timeout")
    .unwrap();
    assert_eq!(
        outcome, None,
        "circuit_breaker_scan must use bulk timeout (600ms) instead of interactive timeout (50ms)"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_delete_returns_shutting_down_and_semaphore_closed_outcomes() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_closed_shutdown.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let target_strm = strm_root.join("Closed.strm");
    std::fs::write(&target_strm, "/mnt/Closed.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_closed", &strm_root, tmp.path());
    task.id = "task_closed".into();
    db.upsert_task(&task).await.unwrap();

    let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(true);
    let coord_shutdown = make_emby_test_coord(db.clone()).with_shutdown_rx(shutdown_rx);
    let out_shutdown = coord_shutdown
        .handle_emby_strm_delete(&cfg, &target_strm, &coord_shutdown.blocking_fs_semaphore())
        .await
        .unwrap();
    assert_eq!(out_shutdown, EmbyDeleteOutcome::ShuttingDown);
    assert!(target_strm.exists());
    coord_shutdown.shutdown_log_writer().await;

    let closed_sem = Arc::new(tokio::sync::Semaphore::new(1));
    closed_sem.close();
    let coord_closed =
        make_emby_test_coord(db.clone()).with_blocking_fs_semaphore(Arc::clone(&closed_sem));
    let out_closed = coord_closed
        .handle_emby_strm_delete(&cfg, &target_strm, &closed_sem)
        .await
        .unwrap();
    assert_eq!(out_closed, EmbyDeleteOutcome::SemaphoreClosed);
    assert!(target_strm.exists());
    coord_closed.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_blocking_propagates_worker_panic_as_error() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_panic.db")).unwrap();
    let sem = Arc::new(tokio::sync::Semaphore::new(1));
    let coord = make_emby_test_coord(db).with_blocking_fs_semaphore(Arc::clone(&sem));

    let err = coord
        .run_emby_blocking_with_timeout::<(), _>(
            &sem,
            Duration::from_secs(2),
            "panic_permit",
            "panic_exec",
            "emby_worker_join_err",
            || panic!("simulated worker panic"),
        )
        .await
        .err()
        .expect("worker panic must surface as JoinError");
    assert!(
        err.to_string().contains("emby_worker_join_err"),
        "expected join_err_label in error message, got: {}",
        err
    );
    assert_eq!(
        sem.available_permits(),
        1,
        "semaphore permit must be released after worker panic"
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_circuit_breaker_disabled_and_count_threshold_skip_disk_scan() {
    let tmp = tempfile::tempdir().unwrap();
    let db = Database::open(&tmp.path().join("emby_breaker_skip_scan.db")).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let target_strm = strm_root.join("Ep01.strm");
    std::fs::write(&target_strm, "/mnt/Ep01.mkv").unwrap();

    let zero_sem = Arc::new(tokio::sync::Semaphore::new(0));
    let coord = make_emby_test_coord(db.clone())
        .with_blocking_fs_semaphore(Arc::clone(&zero_sem))
        .with_blocking_fs_timeouts(Duration::from_millis(50), Duration::from_millis(50));

    // Disabled breaker returns Ok(None) without touching the semaphore or DB.
    let disabled_scope = EmbyBreakerScope {
        task_id: "task_disabled".to_string(),
        task_name: "DisabledTask".to_string(),
        circuit_breaker_enabled: false,
        max_delete_count: 1,
        max_delete_ratio: 0.1,
        strm_roots: vec![strm_root.clone()],
    };
    assert_eq!(
        coord
            .check_emby_circuit_breaker(&disabled_scope, &target_strm, &zero_sem)
            .await
            .unwrap(),
        None
    );

    // Count threshold already exceeded -> NotNeeded skips disk scan even with 0 semaphore permits.
    coord
        .record_task_deletes("task_count_trip", 2)
        .await
        .unwrap();
    let count_scope = EmbyBreakerScope {
        task_id: "task_count_trip".to_string(),
        task_name: "CountTripTask".to_string(),
        circuit_breaker_enabled: true,
        max_delete_count: 2,
        max_delete_ratio: 0.9,
        strm_roots: vec![strm_root],
    };
    let outcome = coord
        .check_emby_circuit_breaker(&count_scope, &target_strm, &zero_sem)
        .await
        .unwrap();
    assert!(
        matches!(
            outcome,
            Some(EmbyDeleteOutcome::CircuitBreakerTriggered { .. })
        ),
        "count-threshold trigger must bypass disk scan and trip immediately, got: {:?}",
        outcome
    );

    coord.shutdown_log_writer().await;
}

#[tokio::test]
async fn test_emby_delete_propagates_record_task_deletes_sqlite_error() {
    let tmp = tempfile::tempdir().unwrap();
    let db_path = tmp.path().join("emby_record_err.db");
    let db = Database::open(&db_path).unwrap();

    let strm_root = tmp.path().join("task_strm");
    std::fs::create_dir_all(&strm_root).unwrap();
    let target_strm = strm_root.join("PostDeleteErr.strm");
    std::fs::write(&target_strm, "/mnt/PostDeleteErr.mkv").unwrap();

    let mut cfg = AppConfig::default();
    cfg.logging.log_save_enabled = false;
    db.save_config(&cfg).await.unwrap();

    let mut task = make_test_meta_task("drv_record_err", &strm_root, tmp.path());
    task.id = "task_record_err".into();
    task.circuit_breaker_enabled = false;
    db.upsert_task(&task).await.unwrap();

    let coord = make_emby_test_coord(db.clone());
    {
        let raw_conn = rusqlite::Connection::open(&db_path).unwrap();
        raw_conn
            .execute_batch("DROP TABLE task_delete_events;")
            .unwrap();
    }

    let err = coord
        .handle_emby_strm_delete(&cfg, &target_strm, &coord.blocking_fs_semaphore())
        .await
        .expect_err("record_task_deletes SQLite failure must propagate as Err");
    assert!(!err.to_string().is_empty());
    assert!(!target_strm.exists());
    assert!(coord
        .log_ring
        .lock()
        .iter()
        .any(|entry| entry.level == "WARN" && entry.scope == "DeleteGuard"));

    coord.shutdown_log_writer().await;
}
