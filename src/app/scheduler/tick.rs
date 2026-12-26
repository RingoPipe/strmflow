use std::collections::{HashMap, HashSet};
use std::time::Duration;
use strmflow::db::DEFAULT_SELF_UPLOAD_TTL_SECS;
use strmflow::engine::SyncCoordinator;
use strmflow::models::{AppConfig, DriveRecord, SyncTask, WorkflowDefinition};
use tokio::time::Instant;

use super::in_flight::InFlightJobTracker;
use super::maintenance::{
    schedule_log_retention_cleanup, schedule_media_migration_rules, schedule_move_stash_sweep,
    schedule_sqlite_maintenance, SqliteMaintenanceConfig, SqliteMaintenanceState,
    SELF_UPLOADS_PRUNE_INTERVAL, WAL_MAINTENANCE_INTERVAL, WAL_MAINTENANCE_THRESHOLD_BYTES,
    WAL_MAINTENANCE_TIMEOUT,
};
use super::sync_jobs::{schedule_task_syncs, schedule_watch_drive_maintenance, SyncScheduleState};
use super::update_check::schedule_update_check;

pub(super) struct SchedulerRuntimeState {
    sync_state: SyncScheduleState,
    fired_cron_minutes: HashMap<String, String>,
    fired_migration_rule_minutes: HashMap<String, String>,
    last_log_cleanup_minute: Option<String>,
    sqlite_maintenance: SqliteMaintenanceState,
    sqlite_maintenance_cfg: SqliteMaintenanceConfig,
    last_move_stash_sweep: Option<Instant>,
    last_update_check: Option<Instant>,
    last_mount_probe: Option<Instant>,
    in_flight: InFlightJobTracker,
    pub(super) scheduled_tasks: tokio::task::JoinSet<()>,
}

impl SchedulerRuntimeState {
    pub(super) fn new() -> Self {
        Self {
            sync_state: SyncScheduleState::default(),
            fired_cron_minutes: HashMap::new(),
            fired_migration_rule_minutes: HashMap::new(),
            last_log_cleanup_minute: None,
            sqlite_maintenance: SqliteMaintenanceState {
                last_wal_checkpoint: Some(Instant::now()),
                last_self_uploads_prune: None,
            },
            sqlite_maintenance_cfg: SqliteMaintenanceConfig {
                wal_threshold_bytes: WAL_MAINTENANCE_THRESHOLD_BYTES,
                wal_interval: WAL_MAINTENANCE_INTERVAL,
                wal_timeout: WAL_MAINTENANCE_TIMEOUT,
                self_uploads_prune_interval: SELF_UPLOADS_PRUNE_INTERVAL,
                self_uploads_ttl_secs: DEFAULT_SELF_UPLOAD_TTL_SECS,
            },
            last_move_stash_sweep: None,
            last_update_check: None,
            last_mount_probe: None,
            in_flight: InFlightJobTracker::default(),
            scheduled_tasks: tokio::task::JoinSet::new(),
        }
    }

    pub(super) fn schedule_pool_error_drain(
        &mut self,
        coord: &SyncCoordinator,
        shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    ) {
        let coord_bg = coord.clone();
        let mut shutdown_bg = shutdown_rx.clone();
        self.in_flight.spawn_if_idle_on(
            "pool_error_drain",
            &mut self.scheduled_tasks,
            async move {
                tokio::select! {
                    _ = coord_bg.drain_pending_pool_errors() => {}
                    _ = shutdown_bg.wait_for(|&shutting_down| shutting_down) => {}
                }
            },
        );
    }
}

struct SchedulerSnapshot {
    cfg: AppConfig,
    workflows: Vec<WorkflowDefinition>,
    tasks: Vec<SyncTask>,
    drives: Vec<DriveRecord>,
    migration_rules: Vec<strmflow::models::MediaMigrationRule>,
}

async fn load_scheduler_snapshot(
    coord: &SyncCoordinator,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
) -> Option<SchedulerSnapshot> {
    if *shutdown_rx.borrow() {
        return None;
    }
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
            return None;
        }
    };
    let mut shutdown_wait = shutdown_rx.clone();
    let load_res = tokio::select! {
        biased;
        _ = shutdown_wait.wait_for(|&shutting_down| shutting_down) => return None,
        res = coord.db.run_blocking(|db| {
            let workflows = db.list_workflows()?;
            let tasks = db.list_tasks()?;
            let drives = db.list_drives()?;
            let migration_rules = db.list_media_migration_rules()?;
            Ok((workflows, tasks, drives, migration_rules))
        }) => res,
    };
    let (workflows, tasks, drives, migration_rules) = match load_res {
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
            return None;
        }
    };

    Some(SchedulerSnapshot {
        cfg,
        workflows,
        tasks,
        drives,
        migration_rules,
    })
}

pub(super) async fn run_scheduler_tick(
    coord: &SyncCoordinator,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    state: &mut SchedulerRuntimeState,
) {
    strmflow::metrics::reap_join_set_finished(&mut state.scheduled_tasks, "scheduled", Some(coord));
    if *shutdown_rx.borrow() {
        return;
    }

    schedule_log_retention_cleanup(
        coord,
        &state.in_flight,
        &mut state.scheduled_tasks,
        &mut state.last_log_cleanup_minute,
    );

    let Some(snapshot) = load_scheduler_snapshot(coord, shutdown_rx).await else {
        return;
    };
    if *shutdown_rx.borrow() {
        return;
    }

    strmflow::workflow::tick_cron_workflows_with_loaded(
        coord,
        snapshot.workflows,
        &mut state.fired_cron_minutes,
        shutdown_rx,
        &mut state.scheduled_tasks,
    );

    let now = Instant::now();

    schedule_sqlite_maintenance(
        &coord.db,
        &state.in_flight,
        &mut state.scheduled_tasks,
        now,
        &mut state.sqlite_maintenance,
        &state.sqlite_maintenance_cfg,
    );
    schedule_move_stash_sweep(
        coord,
        &state.in_flight,
        &mut state.scheduled_tasks,
        now,
        &mut state.last_move_stash_sweep,
    );
    schedule_media_migration_rules(
        coord,
        &snapshot.migration_rules,
        &state.in_flight,
        &mut state.scheduled_tasks,
        &mut state.fired_migration_rule_minutes,
    );
    schedule_update_check(
        coord,
        &snapshot.cfg,
        shutdown_rx,
        &state.in_flight,
        &mut state.scheduled_tasks,
        now,
        &mut state.last_update_check,
    );
    schedule_task_syncs(
        coord,
        &snapshot.tasks,
        &snapshot.drives,
        &state.in_flight,
        &mut state.scheduled_tasks,
        now,
        &mut state.sync_state,
    );
    schedule_watch_drive_maintenance(
        coord,
        &snapshot.cfg,
        snapshot.drives,
        &state.in_flight,
        &mut state.scheduled_tasks,
        now,
        &mut state.sync_state.last_drive_fallback,
    );
    schedule_mount_health_probes(
        coord,
        &snapshot.cfg,
        shutdown_rx,
        &state.in_flight,
        &mut state.scheduled_tasks,
        now,
        &mut state.last_mount_probe,
    );
    state.schedule_pool_error_drain(coord, shutdown_rx);
    {
        let coord_bg = coord.clone();
        let cfg_bg = snapshot.cfg;
        let mut shutdown_bg = shutdown_rx.clone();
        state.in_flight.spawn_if_idle_on(
            "pool_health_recovery",
            &mut state.scheduled_tasks,
            async move {
                tokio::select! {
                    _ = coord_bg.evaluate_pool_recovery(&cfg_bg) => {}
                    _ = shutdown_bg.wait_for(|&shutting_down| shutting_down) => {}
                }
            },
        );
    }
}

pub(super) fn schedule_mount_health_probes(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    now: Instant,
    last_mount_probe: &mut Option<Instant>,
) {
    let active_ids: HashSet<String> = cfg
        .mount_checks
        .iter()
        .filter(|r| r.enabled)
        .map(|r| r.id.clone())
        .collect();
    coord.prune_mount_probes(&active_ids);

    if active_ids.is_empty() || *shutdown_rx.borrow() {
        return;
    }
    let interval = Duration::from_secs(cfg.health_monitor.mount_probe_interval_secs.max(1));
    let due = last_mount_probe
        .map(|ts| now.saturating_duration_since(ts) >= interval)
        .unwrap_or(true);
    if !due {
        return;
    }

    let mut spawned_any = false;
    for rule in cfg.mount_checks.iter().filter(|r| r.enabled).cloned() {
        let coord_bg = coord.clone();
        let cfg_bg = cfg.clone();
        let mut shutdown_bg = shutdown_rx.clone();
        let key = format!("mount_probe:{}", rule.id);
        if in_flight.spawn_if_idle_on(key, scheduled_tasks, async move {
            let policy =
                strmflow::path_confinement::MountSignFilePolicy::from_coordinator(&coord_bg);
            let res = tokio::select! {
                biased;
                _ = shutdown_bg.wait_for(|&shutting_down| shutting_down) => return,
                res = coord_bg.dispatcher.check_mount_rule_with_policy(&rule, policy) => res.map(|_| ()),
            };
            if *shutdown_bg.borrow() {
                return;
            }
            coord_bg
                .report_mount_probe_result(&cfg_bg, &rule, res)
                .await;
        }) {
            spawned_any = true;
        }
    }
    if spawned_any {
        *last_mount_probe = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::{run_scheduler_tick, schedule_mount_health_probes, SchedulerRuntimeState};
    use crate::app::scheduler::in_flight::InFlightJobTracker;
    use std::time::Duration;
    use strmflow::db::Database;
    use strmflow::engine::SyncCoordinator;
    use strmflow::gdrive::GoogleDriveHub;
    use strmflow::integrations::IntegrationDispatcher;
    use strmflow::models::{AppConfig, CloudStatusRule};
    use tokio::time::Instant;

    fn make_coord(tmp: &tempfile::TempDir) -> SyncCoordinator {
        let db = Database::open(&tmp.path().join("tick_mount_probe.db")).unwrap();
        SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled()
    }

    #[tokio::test]
    async fn schedule_mount_health_probes_handles_empty_disabled_and_interval_clamping() {
        let tmp = tempfile::TempDir::new().unwrap();
        let coord = make_coord(&tmp);
        let (_shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let in_flight = InFlightJobTracker::default();
        let mut tasks = tokio::task::JoinSet::new();
        let mut last_probe = None;
        let t0 = Instant::now();

        // Empty or all-disabled rules skip scheduling and leave last_probe unset.
        let mut cfg = AppConfig::default();
        cfg.mount_checks.push(CloudStatusRule {
            id: "r-disabled".to_string(),
            name: "Disabled".to_string(),
            enabled: false,
            sign_file: String::new(),
            sign_file_url: String::new(),
        });
        schedule_mount_health_probes(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t0,
            &mut last_probe,
        );
        assert!(last_probe.is_none());
        assert!(tasks.is_empty());

        // Enabled rule with 0s interval clamps to 1s and fires immediately on first tick.
        cfg.health_monitor.mount_probe_interval_secs = 0;
        cfg.mount_checks.push(CloudStatusRule {
            id: "r-enabled".to_string(),
            name: "Enabled".to_string(),
            enabled: true,
            sign_file: tmp
                .path()
                .join("missing.sign")
                .to_string_lossy()
                .to_string(),
            sign_file_url: String::new(),
        });
        schedule_mount_health_probes(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t0,
            &mut last_probe,
        );
        assert_eq!(last_probe, Some(t0));
        assert_eq!(tasks.len(), 1);
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}

        // Before 1s clamped interval elapses, no new probe is spawned.
        let t_early = t0 + Duration::from_millis(500);
        schedule_mount_health_probes(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t_early,
            &mut last_probe,
        );
        assert_eq!(last_probe, Some(t0));
        assert!(tasks.is_empty());

        // When all enabled probes are already in-flight, last_probe does not advance.
        let t_due = t0 + Duration::from_secs(1);
        in_flight
            .active
            .lock()
            .insert("mount_probe:r-enabled".to_string());
        schedule_mount_health_probes(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t_due,
            &mut last_probe,
        );
        assert_eq!(last_probe, Some(t0));
        assert!(tasks.is_empty());
        in_flight.active.lock().remove("mount_probe:r-enabled");

        // Once idle and 1s elapsed, probe fires again and advances last_probe.
        schedule_mount_health_probes(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t_due,
            &mut last_probe,
        );
        assert_eq!(last_probe, Some(t_due));
        assert_eq!(tasks.len(), 1);
        tasks.abort_all();
        while tasks.join_next().await.is_some() {}
    }

    #[tokio::test]
    async fn run_scheduler_tick_and_mount_probes_skip_spawning_when_shutdown_signalled() {
        let tmp = tempfile::TempDir::new().unwrap();
        let coord = make_coord(&tmp);
        let (_tx, shutdown_rx) = tokio::sync::watch::channel(true);
        let mut state = SchedulerRuntimeState::new();

        run_scheduler_tick(&coord, &shutdown_rx, &mut state).await;
        assert!(state.scheduled_tasks.is_empty());

        let mut cfg = AppConfig::default();
        cfg.mount_checks.push(CloudStatusRule {
            id: "r-shutdown".to_string(),
            name: "Shutdown".to_string(),
            enabled: true,
            sign_file: tmp
                .path()
                .join("missing.sign")
                .to_string_lossy()
                .to_string(),
            sign_file_url: String::new(),
        });
        let in_flight = InFlightJobTracker::default();
        let mut tasks = tokio::task::JoinSet::new();
        let mut last_probe = None;
        schedule_mount_health_probes(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            Instant::now(),
            &mut last_probe,
        );
        assert!(last_probe.is_none());
        assert!(tasks.is_empty());
    }
}
