use super::*;
use crate::db::Database;
use crate::engine::emby_delete::EMBY_DEFAULT_ROOT_TASK_ID;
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
