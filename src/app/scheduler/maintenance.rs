use std::path::PathBuf;
use std::time::Duration;
use strmflow::db::Database;
use strmflow::engine::SyncCoordinator;
use tokio::time::Instant;

use super::InFlightJobTracker;

pub(super) const WAL_MAINTENANCE_THRESHOLD_BYTES: u64 = 32 * 1024 * 1024;
pub(super) const WAL_MAINTENANCE_INTERVAL: Duration = Duration::from_secs(30 * 60);
pub(super) const WAL_MAINTENANCE_TIMEOUT: Duration = Duration::from_secs(5);
pub(super) const SELF_UPLOADS_PRUNE_INTERVAL: Duration = Duration::from_secs(6 * 3600);
pub(super) const MOVE_STASH_SWEEP_INTERVAL: Duration = Duration::from_secs(5 * 60);

pub(crate) fn should_run_wal_maintenance(
    wal_bytes: u64,
    last_run: Option<Instant>,
    now: Instant,
    threshold_bytes: u64,
    interval: Duration,
) -> bool {
    if wal_bytes >= threshold_bytes {
        return true;
    }
    last_run
        .map(|ts| now.saturating_duration_since(ts) >= interval)
        .unwrap_or(false)
}

pub(crate) fn should_run_self_uploads_prune(
    last_run: Option<Instant>,
    now: Instant,
    interval: Duration,
) -> bool {
    last_run
        .map(|ts| now.saturating_duration_since(ts) >= interval)
        .unwrap_or(true)
}

#[derive(Clone, Copy)]
pub(crate) struct SqliteMaintenanceConfig {
    pub(crate) wal_threshold_bytes: u64,
    pub(crate) wal_interval: Duration,
    pub(crate) wal_timeout: Duration,
    pub(crate) self_uploads_prune_interval: Duration,
    pub(crate) self_uploads_ttl_secs: i64,
}

pub(crate) struct SqliteMaintenanceState {
    pub(crate) last_wal_checkpoint: Option<Instant>,
    pub(crate) last_self_uploads_prune: Option<Instant>,
}

pub(crate) fn schedule_sqlite_maintenance(
    db: &Database,
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    now: Instant,
    state: &mut SqliteMaintenanceState,
    cfg: &SqliteMaintenanceConfig,
) {
    let wal_bytes = db.wal_size_bytes();
    if should_run_wal_maintenance(
        wal_bytes,
        state.last_wal_checkpoint,
        now,
        cfg.wal_threshold_bytes,
        cfg.wal_interval,
    ) {
        let db_bg = db.clone();
        let wal_timeout = cfg.wal_timeout;
        if in_flight.spawn_if_idle_on("sqlite_wal_checkpoint", scheduled_tasks, async move {
            let _ = db_bg
                .checkpoint_wal_best_effort("scheduled_maintenance", wal_timeout)
                .await;
        }) {
            state.last_wal_checkpoint = Some(now);
        }
    }

    if should_run_self_uploads_prune(
        state.last_self_uploads_prune,
        now,
        cfg.self_uploads_prune_interval,
    ) {
        let db_bg = db.clone();
        let self_uploads_ttl_secs = cfg.self_uploads_ttl_secs;
        if in_flight.spawn_if_idle_on("sqlite_self_uploads_prune", scheduled_tasks, async move {
            match db_bg
                .prune_expired_self_uploads(self_uploads_ttl_secs)
                .await
            {
                Ok(pruned) if pruned > 0 => {
                    tracing::debug!(
                        "Pruned {} expired self_uploads row(s) older than {}s",
                        pruned,
                        self_uploads_ttl_secs
                    );
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!("Failed to prune expired self_uploads rows: {}", err);
                }
            }
        }) {
            state.last_self_uploads_prune = Some(now);
        }
    }
}

pub(super) fn schedule_move_stash_sweep(
    coord: &SyncCoordinator,
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    now: Instant,
    last_sweep: &mut Option<Instant>,
) {
    let due = last_sweep
        .map(|ts| now.saturating_duration_since(ts) >= MOVE_STASH_SWEEP_INTERVAL)
        .unwrap_or(true);
    if !due {
        return;
    }
    let coord_bg = coord.clone();
    if in_flight.spawn_if_idle_on("move_stash_sweep", scheduled_tasks, async move {
        if let Ok(swept) =
            strmflow::engine::media_migrate::sweep_expired_move_stashes(&coord_bg).await
        {
            if swept > 0 {
                tracing::debug!(swept, "Swept expired cross-drive move stash directories");
            }
        }
        let _ = coord_bg
            .db
            .prune_expired_media_meta_cache(chrono::Utc::now().timestamp())
            .await;
    }) {
        *last_sweep = Some(now);
    }
}

pub(super) fn schedule_media_migration_rules(
    coord: &SyncCoordinator,
    rules: &[strmflow::models::MediaMigrationRule],
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    fired_rule_minutes: &mut std::collections::HashMap<String, String>,
) {
    let now_local = chrono::Local::now();
    let minute_key = now_local.format("%Y-%m-%d %H:%M").to_string();
    fired_rule_minutes.retain(|_, v| v == &minute_key);
    for rule in rules {
        if !rule.enabled || rule.cron_expr.trim().is_empty() {
            continue;
        }
        if fired_rule_minutes.get(&rule.id).map(String::as_str) == Some(minute_key.as_str()) {
            continue;
        }
        if !strmflow::cron_expr::cron_matches_local(rule.cron_expr.trim(), &now_local)
            .unwrap_or(false)
        {
            continue;
        }
        fired_rule_minutes.insert(rule.id.clone(), minute_key.clone());
        let coord_bg = coord.clone();
        let rule_id = rule.id.clone();
        let rule_name = rule.name.clone();
        let key = format!("media_migration_rule:{}", rule_id);
        in_flight.spawn_if_idle_on(&key, scheduled_tasks, async move {
            match strmflow::engine::media_catalog::run_media_migration_rule(
                &coord_bg, &rule_id, false,
            )
            .await
            {
                Ok(report) => {
                    if report.matched_count > 0 {
                        coord_bg.emit_log(
                            "INFO",
                            "MediaMigrate",
                            format!(
                                "定时归档规则「{}」执行完成：命中 {} 项，执行 {} 项{}",
                                rule_name,
                                report.matched_count,
                                report.executed_count,
                                if report.approval_batch_id.is_some() {
                                    "（已生成待办审批）"
                                } else {
                                    ""
                                }
                            ),
                        );
                    }
                }
                Err(err) => {
                    coord_bg.emit_log(
                        "ERROR",
                        "MediaMigrate",
                        format!("定时归档规则「{}」执行失败: {}", rule_name, err),
                    );
                }
            }
        });
    }
}

pub(super) fn schedule_log_retention_cleanup(
    coord: &SyncCoordinator,
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    last_log_cleanup_minute: &mut Option<String>,
) {
    // Scheduled log retention cleanup based on LoggingConfig.cleanup_cron
    let logging_cfg = coord.logging_config();
    let now_local = chrono::Local::now();
    if strmflow::logging::should_run_log_retention_cleanup(
        &logging_cfg,
        &now_local,
        last_log_cleanup_minute,
    ) {
        let coord_bg = coord.clone();
        let log_dir = PathBuf::from(logging_cfg.log_dir);
        let retention_days = logging_cfg.retention_days;
        in_flight.spawn_if_idle_on("log_retention_cleanup", scheduled_tasks, async move {
            let removed = coord_bg.cleanup_expired_logs(log_dir, retention_days).await;
            if removed > 0 {
                coord_bg.emit_log(
                    "INFO",
                    "LogCleanup",
                    format!(
                        "定时日志清理完成：已删除 {} 个超过 {} 天的历史日志文件",
                        removed, retention_days
                    ),
                );
            }
        });
    }
}
