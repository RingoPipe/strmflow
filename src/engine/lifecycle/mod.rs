mod control;
mod guards;
mod registration;
mod tracking;

pub(super) use guards::ActiveJobsState;
pub use guards::{ActiveJobGuard, ShutdownControlGuard};

#[cfg(test)]
mod tests {
    use crate::db::Database;
    use crate::engine::SyncCoordinator;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use crate::models::TaskRunJobOutcome;
    use std::sync::Arc;
    use std::time::Duration;
    use tempfile::TempDir;
    use tokio::sync::Notify;

    fn make_coord() -> (TempDir, SyncCoordinator) {
        let dir = TempDir::new().expect("temp dir");
        let db = Database::open(&dir.path().join("lifecycle.db")).expect("open db");
        let (tx, rx) = tokio::sync::watch::channel(false);
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).expect("hub"),
            IntegrationDispatcher::new().expect("dispatcher"),
        )
        .with_shutdown_rx(rx)
        .with_shutdown_tx(tx)
        .with_disk_logging_disabled();
        (dir, coord)
    }

    fn make_outcome(job_id: &str, status: &str) -> TaskRunJobOutcome {
        TaskRunJobOutcome {
            job_id: job_id.to_string(),
            task_id: format!("task-{job_id}"),
            task_name: format!("Task {job_id}"),
            status: status.to_string(),
            stats: None,
            error: None,
            finished_at: None,
        }
    }

    #[tokio::test]
    async fn test_begin_job_capabilities_and_guard_drop_cleanup() {
        let (_dir, coord) = make_coord();

        let g_tree = coord.begin_job("tree_pull", "d1", "Drive 1", "Pull", "Init");
        let g_sync = coord.begin_job("task_sync", "t1", "Task 1", "Sync", "Scan");
        let g_custom = coord.begin_job("custom_kind", "c1", "Custom", "Run", "Start");

        let jobs = coord.list_active_jobs();
        assert_eq!(jobs.len(), 3);

        let tree_job = jobs.iter().find(|j| j.id == g_tree.id()).unwrap();
        assert!(tree_job.can_pause);
        assert!(tree_job.can_cancel);
        assert_eq!(tree_job.state, "running");

        let sync_job = jobs.iter().find(|j| j.id == g_sync.id()).unwrap();
        assert!(!sync_job.can_pause);
        assert!(sync_job.can_cancel);

        let custom_job = jobs.iter().find(|j| j.id == g_custom.id()).unwrap();
        assert!(!custom_job.can_pause);
        assert!(!custom_job.can_cancel);

        assert!(coord.has_active_job("tree_pull", "d1"));
        assert_eq!(
            coord.find_active_job_id("tree_pull", "d1").as_deref(),
            Some(g_tree.id())
        );
        assert!(coord.get_job_control(g_tree.id()).is_some());

        let ctrl_tree = g_tree.control();
        drop(g_tree);
        assert!(ctrl_tree.is_cancelled());
        assert!(!coord.has_active_job("tree_pull", "d1"));
        assert!(coord.get_job_control(tree_job.id.as_str()).is_none());

        drop(g_sync);
        drop(g_custom);
        assert!(!coord.has_active_work());
    }

    #[tokio::test]
    async fn test_try_begin_unique_job_enforces_uniqueness_and_shutdown() {
        let (_dir, coord) = make_coord();

        let g1 = coord
            .try_begin_unique_job("task_sync", "t1", "Task 1", "Sync", "Init")
            .expect("first unique job should succeed");
        assert!(
            coord
                .try_begin_unique_job("task_sync", "t1", "Task 1", "Sync", "Init")
                .is_none(),
            "duplicate (kind, target_id) must be rejected"
        );

        // Different target_id or different kind is allowed.
        let g2 = coord
            .try_begin_unique_job("task_sync", "t2", "Task 2", "Sync", "Init")
            .expect("different target_id should succeed");
        let g3 = coord
            .try_begin_unique_job("drive_inc", "t1", "Drive 1", "Inc", "Init")
            .expect("different kind should succeed");

        drop(g1);
        let g1_again = coord
            .try_begin_unique_job("task_sync", "t1", "Task 1", "Sync", "Init")
            .expect("should re-acquire after drop");

        // During shutdown, unique jobs are rejected and begin_job starts in cancelling state.
        coord.request_graceful_shutdown();
        assert!(coord
            .try_begin_unique_job("task_sync", "t3", "Task 3", "Sync", "Init")
            .is_none());

        let g_shutdown = coord.begin_job("tree_pull", "d-shut", "Drive", "Pull", "Init");
        assert!(g_shutdown.control().is_cancelled());
        let jobs = coord.list_active_jobs();
        let shut_job = jobs.iter().find(|j| j.id == g_shutdown.id()).unwrap();
        assert_eq!(shut_job.state, "cancelling");

        drop(g_shutdown);
        drop(g1_again);
        drop(g2);
        drop(g3);
    }

    #[tokio::test]
    async fn test_pause_resume_cancel_and_cancel_all_transitions() {
        let (_dir, coord) = make_coord();

        // Missing job errors.
        assert!(coord.pause_job("missing").is_err());
        assert!(coord.resume_job("missing").is_err());
        assert!(coord.cancel_job("missing").is_err());

        let g_tree = coord.begin_job("tree_pull", "d1", "Drive 1", "Pull", "Listing");
        let g_sync = coord.begin_job("task_sync", "t1", "Task 1", "Sync", "Scanning");
        let g_custom = coord.begin_job("custom_kind", "c1", "Custom", "Run", "Working");

        // Non-pausable and non-cancellable errors.
        assert!(coord.pause_job(g_sync.id()).is_err());
        assert!(coord.cancel_job(g_custom.id()).is_err());

        // Valid pause -> resume -> cancel sequence on pausable job.
        coord.pause_job(g_tree.id()).unwrap();
        assert!(g_tree.control().is_paused());
        assert_eq!(
            coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.id == g_tree.id())
                .unwrap()
                .state,
            "paused"
        );

        coord.resume_job(g_tree.id()).unwrap();
        assert!(!g_tree.control().is_paused());
        assert_eq!(
            coord
                .list_active_jobs()
                .into_iter()
                .find(|j| j.id == g_tree.id())
                .unwrap()
                .state,
            "running"
        );

        coord.cancel_job(g_tree.id()).unwrap();
        assert!(g_tree.control().is_cancelled());
        assert!(coord.pause_job(g_tree.id()).is_err());
        assert!(coord.resume_job(g_tree.id()).is_err());

        // cancel_all_active_jobs cancels all jobs including custom_kind.
        let count = coord.cancel_all_active_jobs();
        assert_eq!(count, 3);
        assert!(g_sync.control().is_cancelled());
        assert!(g_custom.control().is_cancelled());
        assert!(coord
            .list_active_jobs()
            .iter()
            .all(|j| j.state == "cancelling"));

        drop(g_tree);
        drop(g_sync);
        drop(g_custom);
    }

    #[tokio::test]
    async fn test_update_job_metadata_and_progress_preserve_cancelling_phase() {
        let (_dir, coord) = make_coord();
        let g = coord.begin_job("tree_pull", "d1", "OldName", "Pull", "Phase 1");

        coord.update_job_metadata(g.id(), "NewName", "Phase 2");
        coord.update_job_progress(g.id(), "Phase 3", 10, Some(100));
        coord.update_job_progress(g.id(), "Phase 4", 25, None);

        let job = coord.list_active_jobs().pop().unwrap();
        assert_eq!(job.target_name, "NewName");
        assert_eq!(job.phase, "Phase 4");
        assert_eq!(job.processed, 25);
        assert_eq!(job.total, Some(100));

        // Once cancelling, phase stays protected while target_name and processed still update.
        coord.cancel_job(g.id()).unwrap();
        let cancelling_phase = coord.list_active_jobs().pop().unwrap().phase;
        coord.update_job_metadata(g.id(), "RenamedDuringCancel", "ShouldNotOverwrite");
        coord.update_job_progress(g.id(), "ShouldNotOverwriteEither", 42, Some(50));

        let job = coord.list_active_jobs().pop().unwrap();
        assert_eq!(job.target_name, "RenamedDuringCancel");
        assert_eq!(job.phase, cancelling_phase);
        assert_eq!(job.processed, 42);
        assert_eq!(job.total, Some(50));
    }

    #[tokio::test]
    async fn test_task_run_outcomes_synthesis_overwrite_and_fifo_eviction() {
        let (_dir, coord) = make_coord();

        // Active task_sync synthesizes a running outcome; non-task_sync returns None.
        let g_sync = coord.begin_job("task_sync", "t-1", "SyncOne", "Sync", "Running");
        let g_tree = coord.begin_job("tree_pull", "d-1", "TreeOne", "Pull", "Running");

        let running = coord
            .get_task_run_outcome(g_sync.id())
            .expect("active task_sync should synthesize running outcome");
        assert_eq!(running.status, "running");
        assert_eq!(running.task_id, "t-1");
        assert_eq!(running.task_name, "SyncOne");
        assert!(coord.get_task_run_outcome(g_tree.id()).is_none());

        // Recorded outcome takes precedence and persists after guard drops.
        coord.record_task_run_outcome(make_outcome(g_sync.id(), "success"));
        let sync_id = g_sync.id().to_string();
        drop(g_sync);
        drop(g_tree);
        assert_eq!(
            coord.get_task_run_outcome(&sync_id).unwrap().status,
            "success"
        );

        // Overwriting an existing outcome updates in place without duplicating order entries.
        coord.record_task_run_outcome(make_outcome(&sync_id, "failed"));
        assert_eq!(
            coord.get_task_run_outcome(&sync_id).unwrap().status,
            "failed"
        );

        // Fill beyond 64 distinct outcomes and verify FIFO eviction of the oldest entry.
        for i in 0..64 {
            coord.record_task_run_outcome(make_outcome(&format!("evict-{i}"), "ok"));
        }
        assert!(
            coord.get_task_run_outcome(&sync_id).is_none(),
            "oldest outcome should be evicted once capacity exceeds 64"
        );
        assert!(coord.get_task_run_outcome("evict-0").is_some());
        assert!(coord.get_task_run_outcome("evict-63").is_some());
    }

    #[tokio::test]
    async fn test_shutdown_linked_control_and_drain_helpers() {
        let (_dir, coord) = make_coord();

        // Idle drain returns immediately.
        assert!(coord.wait_for_drain(Duration::from_millis(50)).await);
        assert!(
            coord
                .drain_background_tasks(Duration::from_millis(50))
                .await
        );

        // Dropping a ShutdownControlGuard before shutdown aborts watcher without cancelling control.
        let guard_early = coord.shutdown_linked_control();
        let ctrl_early = guard_early.control_arc();
        assert!(!guard_early.control().is_cancelled());
        drop(guard_early);
        assert!(!ctrl_early.is_cancelled());

        // Active ShutdownControlGuard is cancelled when coordinator shuts down.
        let guard_live = coord.shutdown_linked_control();
        let job_guard = coord.begin_job("task_sync", "t-drain", "Drain", "Sync", "Run");
        assert!(!coord.wait_for_drain(Duration::from_millis(15)).await);

        let release = Arc::new(Notify::new());
        let release_bg = Arc::clone(&release);
        let coord_bg = coord.clone();
        assert!(coord.spawn_background_task(async move {
            release_bg.notified().await;
            let _ = coord_bg.is_shutting_down();
        }));

        // Background task still blocked -> timeout returns false, then succeeds once unblocked.
        assert!(
            !coord
                .drain_background_tasks(Duration::from_millis(15))
                .await
        );

        let release_done = Arc::new(Notify::new());
        let release_done_bg = Arc::clone(&release_done);
        assert!(coord.spawn_background_task(async move {
            release_done_bg.notified().await;
        }));
        release_done.notify_one();
        assert!(
            coord
                .drain_background_tasks(Duration::from_millis(500))
                .await
        );

        // Release job guard once shutdown_drain cancels it.
        let job_ctrl = job_guard.control();
        tokio::spawn(async move {
            job_ctrl.cancelled().await;
            drop(job_guard);
        });
        assert!(coord.shutdown_drain(Duration::from_millis(500)).await);
        assert!(!coord.has_active_work());

        // Triggering shutdown cancels live shutdown-linked control and makes future ones pre-cancelled.
        coord.request_graceful_shutdown();
        let cancelled =
            tokio::time::timeout(Duration::from_millis(500), guard_live.control().cancelled())
                .await;
        assert!(cancelled.is_ok());

        let guard_after = coord.shutdown_linked_control();
        assert!(guard_after.control().is_cancelled());
        release.notify_one();
    }

    #[test]
    fn test_shutdown_linked_control_outside_tokio_runtime_does_not_panic() {
        let (_dir, coord) = make_coord();
        let guard = coord.shutdown_linked_control();
        assert!(!guard.control().is_cancelled());
        drop(guard);

        coord.request_graceful_shutdown();
        let guard_shut = coord.shutdown_linked_control();
        assert!(guard_shut.control().is_cancelled());
    }

    #[tokio::test]
    async fn test_try_begin_unique_job_concurrent_contention_allows_single_winner() {
        let (_dir, coord) = make_coord();
        let barrier = Arc::new(tokio::sync::Barrier::new(8));
        let mut handles = Vec::with_capacity(8);
        for _ in 0..8 {
            let c = coord.clone();
            let b = Arc::clone(&barrier);
            handles.push(tokio::spawn(async move {
                b.wait().await;
                let guard = c.try_begin_unique_job("task_sync", "t-race", "Race", "Sync", "Run");
                let won = guard.is_some();
                b.wait().await;
                drop(guard);
                won
            }));
        }
        let mut winners = 0usize;
        for h in handles {
            if h.await.expect("worker should join") {
                winners += 1;
            }
        }
        assert_eq!(winners, 1);
        assert!(!coord.has_active_job("task_sync", "t-race"));
    }

    #[tokio::test]
    async fn test_drain_background_tasks_handles_max_duration_without_overflow() {
        let (_dir, coord) = make_coord();
        let release = Arc::new(Notify::new());
        let release_bg = Arc::clone(&release);
        assert!(coord.spawn_background_task(async move {
            release_bg.notified().await;
        }));
        release.notify_one();
        assert!(coord.drain_background_tasks(Duration::MAX).await);
    }
}
