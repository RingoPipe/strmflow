mod in_flight;
mod maintenance;
mod sync_jobs;
mod tick;
mod update_check;

use std::time::Duration;
use strmflow::engine::SyncCoordinator;
use tokio::time::MissedTickBehavior;

use super::shutdown::drain_join_set;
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
                _ = ticker.tick() => true,
                _ = coord.wait_pool_error_signal() => false,
                _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => {
                    break;
                }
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
