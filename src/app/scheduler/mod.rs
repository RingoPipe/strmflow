mod maintenance;
mod sync_jobs;
mod update_check;

use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use strmflow::db::DEFAULT_SELF_UPLOAD_TTL_SECS;
use strmflow::engine::SyncCoordinator;
use tokio::time::{Instant, MissedTickBehavior};

use super::shutdown::drain_join_set;
use maintenance::{
    schedule_log_retention_cleanup, SELF_UPLOADS_PRUNE_INTERVAL, WAL_MAINTENANCE_INTERVAL,
    WAL_MAINTENANCE_THRESHOLD_BYTES, WAL_MAINTENANCE_TIMEOUT,
};
pub(crate) use maintenance::{
    schedule_sqlite_maintenance, SqliteMaintenanceConfig, SqliteMaintenanceState,
};
#[cfg(test)]
pub(crate) use maintenance::{should_run_self_uploads_prune, should_run_wal_maintenance};
use sync_jobs::{schedule_task_syncs, schedule_watch_drive_maintenance, SyncScheduleState};
use update_check::schedule_update_check;

#[derive(Clone, Default)]
pub(crate) struct InFlightJobTracker {
    pub(crate) active: Arc<Mutex<HashSet<String>>>,
}

pub(crate) struct InFlightJobGuard {
    active: Arc<Mutex<HashSet<String>>>,
    key: String,
}

impl Drop for InFlightJobGuard {
    fn drop(&mut self) {
        self.active.lock().remove(&self.key);
    }
}

impl InFlightJobTracker {
    fn try_acquire(&self, key: impl Into<String>) -> Option<InFlightJobGuard> {
        let key = key.into();
        let mut active = self.active.lock();
        if active.insert(key.clone()) {
            Some(InFlightJobGuard {
                active: Arc::clone(&self.active),
                key,
            })
        } else {
            None
        }
    }

    #[cfg(test)]
    pub(crate) fn spawn_if_idle<F>(&self, key: impl Into<String>, fut: F) -> bool
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let Some(guard) = self.try_acquire(key) else {
            return false;
        };
        tokio::spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }

    pub(crate) fn spawn_if_idle_on<F>(
        &self,
        key: impl Into<String>,
        tasks: &mut tokio::task::JoinSet<()>,
        fut: F,
    ) -> bool
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let Some(guard) = self.try_acquire(key) else {
            return false;
        };
        tasks.spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }
}

pub(crate) fn spawn_background_schedulers(
    coord: SyncCoordinator,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
    drain_budget: Duration,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut sync_state = SyncScheduleState::default();
        let mut fired_cron_minutes: HashMap<String, String> = HashMap::new();
        let mut last_log_cleanup_minute: Option<String> = None;
        let mut sqlite_maintenance = SqliteMaintenanceState {
            last_wal_checkpoint: Some(Instant::now()),
            last_self_uploads_prune: None,
        };
        let sqlite_maintenance_cfg = SqliteMaintenanceConfig {
            wal_threshold_bytes: WAL_MAINTENANCE_THRESHOLD_BYTES,
            wal_interval: WAL_MAINTENANCE_INTERVAL,
            wal_timeout: WAL_MAINTENANCE_TIMEOUT,
            self_uploads_prune_interval: SELF_UPLOADS_PRUNE_INTERVAL,
            self_uploads_ttl_secs: DEFAULT_SELF_UPLOAD_TTL_SECS,
        };
        let mut last_update_check: Option<Instant> = None;
        let in_flight = InFlightJobTracker::default();
        let mut scheduled_tasks: tokio::task::JoinSet<()> = tokio::task::JoinSet::new();

        let mut ticker = tokio::time::interval(Duration::from_secs(15));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Skip);
        // Consume the immediate initial tick so startup preserves the 15s delay before the first run.
        ticker.tick().await;

        loop {
            if *shutdown_rx.borrow() {
                break;
            }
            tokio::select! {
                _ = ticker.tick() => {}
                _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => {
                    break;
                }
            }
            if *shutdown_rx.borrow() {
                break;
            }
            strmflow::metrics::reap_join_set_finished(
                &mut scheduled_tasks,
                "scheduled",
                Some(&coord),
            );

            schedule_log_retention_cleanup(
                &coord,
                &in_flight,
                &mut scheduled_tasks,
                &mut last_log_cleanup_minute,
            );

            let cfg = match coord.db.load_config() {
                Ok(cfg) => cfg,
                Err(err) => {
                    tracing::error!(
                        component = "scheduler",
                        kind = "load_config",
                        error = %err,
                        "Background scheduler failed to load config"
                    );
                    strmflow::metrics::record_background_error("scheduler", "load_config");
                    coord.emit_log(
                        "ERROR",
                        "Scheduler",
                        format!("定时调度器加载配置失败: {}", err),
                    );
                    continue;
                }
            };
            let (workflows, tasks, drives) = match coord
                .db
                .run_blocking(|db| {
                    let workflows = db.list_workflows()?;
                    let tasks = db.list_tasks()?;
                    let drives = db.list_drives()?;
                    Ok((workflows, tasks, drives))
                })
                .await
            {
                Ok(data) => data,
                Err(err) => {
                    tracing::error!(
                        component = "scheduler",
                        kind = "load_state",
                        error = %err,
                        "Background scheduler failed to load workflows/tasks/drives"
                    );
                    strmflow::metrics::record_background_error("scheduler", "load_state");
                    coord.emit_log(
                        "ERROR",
                        "Scheduler",
                        format!("定时调度器读取任务/网盘状态失败: {}", err),
                    );
                    continue;
                }
            };
            strmflow::workflow::tick_cron_workflows_with_loaded(
                &coord,
                workflows,
                &mut fired_cron_minutes,
                &shutdown_rx,
                &mut scheduled_tasks,
            );

            let now = Instant::now();

            schedule_sqlite_maintenance(
                &coord.db,
                &in_flight,
                &mut scheduled_tasks,
                now,
                &mut sqlite_maintenance,
                &sqlite_maintenance_cfg,
            );
            schedule_update_check(
                &coord,
                &cfg,
                &in_flight,
                &mut scheduled_tasks,
                now,
                &mut last_update_check,
            );
            schedule_task_syncs(
                &coord,
                &tasks,
                &in_flight,
                &mut scheduled_tasks,
                now,
                &mut sync_state,
            );
            schedule_watch_drive_maintenance(
                &coord,
                &cfg,
                drives,
                &in_flight,
                &mut scheduled_tasks,
                now,
                &mut sync_state.last_drive_fallback,
            );
        }

        let _ = drain_join_set(
            &mut scheduled_tasks,
            drain_budget,
            "scheduled",
            Some(&coord),
        )
        .await;
    })
}
