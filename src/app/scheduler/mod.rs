mod in_flight;
mod maintenance;
mod sync_jobs;
mod tick;
mod update_check;

use std::time::Duration;
use strmflow::engine::SyncCoordinator;
use tokio::time::MissedTickBehavior;

use super::shutdown::{clamp_timer_budget, drain_join_set};
pub(crate) use in_flight::InFlightJobTracker;
#[cfg(test)]
pub(crate) use maintenance::{
    schedule_sqlite_maintenance, should_run_self_uploads_prune, should_run_wal_maintenance,
    SqliteMaintenanceConfig, SqliteMaintenanceState,
};
use tick::{run_scheduler_tick, SchedulerRuntimeState};

pub(crate) fn spawn_background_schedulers(
    coord: SyncCoordinator,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    drain_budget: Duration,
) -> tokio::task::JoinHandle<()> {
    let drain_budget = clamp_timer_budget(drain_budget);
    tokio::spawn(async move {
        let mut state = SchedulerRuntimeState::new();

        let mut ticker = tokio::time::interval(Duration::from_secs(15));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        // Consume the immediate initial tick so startup preserves the 15s delay before the first run.
        ticker.tick().await;

        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            let run_tick = tokio::select! {
                biased;
                _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => {
                    break;
                }
                _ = ticker.tick() => true,
                _ = coord.wait_pool_error_signal() => false,
            };
            if *shutdown_rx.borrow() {
                break;
            }
            if run_tick {
                run_scheduler_tick(&coord, &shutdown_rx, &mut state).await;
            } else {
                strmflow::metrics::reap_join_set_finished(
                    &mut state.scheduled_tasks,
                    "scheduled",
                    Some(&coord),
                );
                state.schedule_pool_error_drain(&coord, &shutdown_rx);
            }
        }

        let _ = drain_join_set(
            &mut state.scheduled_tasks,
            drain_budget,
            "scheduled",
            Some(&coord),
        )
        .await;
    })
}

#[cfg(test)]
mod tests {
    use super::spawn_background_schedulers;
    use std::time::Duration;
    use strmflow::db::Database;
    use strmflow::engine::SyncCoordinator;
    use strmflow::gdrive::GoogleDriveHub;
    use strmflow::integrations::IntegrationDispatcher;

    fn make_coord(tmp: &tempfile::TempDir, name: &str) -> SyncCoordinator {
        let db = Database::open(&tmp.path().join(name)).unwrap();
        SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled()
    }

    #[tokio::test]
    async fn spawn_background_schedulers_exits_when_pre_signalled_or_sender_dropped() {
        let tmp = tempfile::TempDir::new().unwrap();

        // Already-signalled shutdown channel exits immediately without running a tick.
        let coord1 = make_coord(&tmp, "sched_presignalled.db");
        let (_tx1, rx1) = tokio::sync::watch::channel(true);
        let h1 = spawn_background_schedulers(coord1, rx1, Duration::from_secs(2));
        tokio::time::timeout(Duration::from_secs(2), h1)
            .await
            .expect("pre-signalled scheduler should exit promptly")
            .expect("scheduler task should not panic");

        // Dropping the shutdown sender also terminates the scheduler loop cleanly.
        let coord2 = make_coord(&tmp, "sched_dropped_tx.db");
        let (tx2, rx2) = tokio::sync::watch::channel(false);
        let h2 = spawn_background_schedulers(coord2, rx2, Duration::from_secs(2));
        drop(tx2);
        tokio::time::timeout(Duration::from_secs(2), h2)
            .await
            .expect("scheduler should exit when shutdown sender is dropped")
            .expect("scheduler task should not panic");
    }
}
