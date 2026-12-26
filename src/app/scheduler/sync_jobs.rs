use std::collections::{HashMap, HashSet};
use std::time::Duration;
use strmflow::engine::{
    prune_watch_renewal_throttles, renew_drive_watch_channel_scheduled, should_renew_watch_channel,
    SyncCoordinator,
};
use strmflow::models::{AppConfig, DriveRecord, SyncTask, SyncTriggerMode};
use tokio::time::Instant;

use super::InFlightJobTracker;

#[derive(Default)]
pub(super) struct SyncScheduleState {
    pub(super) last_task_poll: HashMap<String, Instant>,
    pub(super) last_task_full: HashMap<String, Instant>,
    pub(super) last_drive_fallback: HashMap<String, Instant>,
}

pub(super) fn schedule_task_syncs(
    coord: &SyncCoordinator,
    tasks: &[SyncTask],
    drives: &[DriveRecord],
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    now: Instant,
    state: &mut SyncScheduleState,
) {
    let drive_supports_incremental = |drive_id: &str| {
        drives.iter().any(|d| {
            d.drive_id == drive_id && d.provider_type.capabilities().supports_incremental_cursor
        })
    };
    // Per-task interval incremental polling and periodic full tree sync
    let mut drives_to_poll_now = Vec::new();
    for t in tasks.iter().filter(|t| t.enabled) {
        if t.poll_interval_seconds >= 30
            && !t.drive_id.is_empty()
            && drive_supports_incremental(&t.drive_id)
        {
            let due = state
                .last_task_poll
                .get(&t.id)
                .map(|ts| ts.elapsed() >= Duration::from_secs(t.poll_interval_seconds))
                .unwrap_or(true);
            if due {
                state.last_task_poll.insert(t.id.clone(), now);
                if !drives_to_poll_now.contains(&t.drive_id) {
                    drives_to_poll_now.push(t.drive_id.clone());
                }
            }
        }
        if t.full_sync_interval_hours > 0 {
            let due = state
                .last_task_full
                .get(&t.id)
                .map(|ts| ts.elapsed() >= Duration::from_secs(t.full_sync_interval_hours * 3600))
                .unwrap_or(false); // Don't auto-fire full sync immediately on boot
            state.last_task_full.entry(t.id.clone()).or_insert(now);
            if due {
                let mode = if !t.drive_id.is_empty() {
                    SyncTriggerMode::FullTree
                } else {
                    SyncTriggerMode::FullLocal
                };
                let coord_bg = coord.clone();
                let task_id = t.id.clone();
                let key = format!("full_sync:{}", task_id);
                if in_flight.spawn_if_idle_on(key, scheduled_tasks, async move {
                    if let Err(err) = coord_bg
                        .run_task_full_sync(&task_id, mode, false, false)
                        .await
                    {
                        tracing::error!(
                            component = "scheduler",
                            kind = "full_sync",
                            task_id = %task_id,
                            error = %err,
                            "Scheduled full sync failed"
                        );
                        strmflow::metrics::record_background_error("scheduler", "full_sync");
                        coord_bg.emit_log(
                            "ERROR",
                            "ScheduledFullSync",
                            format!("定时全量同步异常 ({}): {}", task_id, err),
                        );
                    }
                }) {
                    state.last_task_full.insert(t.id.clone(), now);
                }
            }
        }
    }

    for did in drives_to_poll_now {
        let coord_bg = coord.clone();
        let key = format!("inc_poll:{}", did);
        in_flight.spawn_if_idle_on(key, scheduled_tasks, async move {
            let shutdown_ctrl = coord_bg.shutdown_linked_control();
            if let Err(err) = coord_bg
                .run_drive_incremental_sync_with_control(
                    &did,
                    "ScheduledIncremental",
                    false,
                    Some(shutdown_ctrl.control()),
                )
                .await
            {
                if !shutdown_ctrl.control().is_cancelled() {
                    tracing::error!(
                        component = "scheduler",
                        kind = "incremental_poll",
                        drive_id = %did,
                        error = %err,
                        "Scheduled incremental sync failed"
                    );
                    strmflow::metrics::record_background_error("scheduler", "incremental_poll");
                    coord_bg.emit_log(
                        "ERROR",
                        "ScheduledIncremental",
                        format!("定时增量同步异常 ({}): {}", did, err),
                    );
                }
            }
        });
    }
}

pub(super) fn schedule_watch_drive_maintenance(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    drives: Vec<DriveRecord>,
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    now: Instant,
    last_drive_fallback: &mut HashMap<String, Instant>,
) {
    // Fallback poll for webhook-watched drives and 6-day channel renewal
    let fallback_secs = cfg.server.fallback_poll_minutes.saturating_mul(60);
    let now_epoch_ms = chrono::Utc::now().timestamp() * 1000;
    let active_watch_ids: HashSet<String> = drives
        .iter()
        .filter(|d| !d.watch_channel_id.is_empty())
        .map(|d| d.drive_id.clone())
        .collect();
    prune_watch_renewal_throttles(coord, active_watch_ids.iter().map(String::as_str));
    coord.prune_watch_failures(&active_watch_ids);

    for d in drives {
        if d.watch_channel_id.is_empty() || !d.provider_type.capabilities().supports_push_watch {
            continue;
        }
        // Fallback poll every N minutes even with an active webhook to catch missed events.
        if fallback_secs >= 60 {
            let due = last_drive_fallback
                .get(&d.drive_id)
                .map(|ts| ts.elapsed() >= Duration::from_secs(fallback_secs))
                .unwrap_or(false);
            last_drive_fallback.entry(d.drive_id.clone()).or_insert(now);
            if due {
                let coord_bg = coord.clone();
                let drive_id = d.drive_id.clone();
                let key = format!("fallback_poll:{}", drive_id);
                if in_flight.spawn_if_idle_on(key, scheduled_tasks, async move {
                    let shutdown_ctrl = coord_bg.shutdown_linked_control();
                    if let Err(err) = coord_bg
                        .run_drive_incremental_sync_with_control(
                            &drive_id,
                            "WebhookFallbackPoll",
                            false,
                            Some(shutdown_ctrl.control()),
                        )
                        .await
                    {
                        if !shutdown_ctrl.control().is_cancelled() {
                            tracing::error!(
                                component = "scheduler",
                                kind = "fallback_poll",
                                drive_id = %drive_id,
                                error = %err,
                                "Webhook fallback incremental sync failed"
                            );
                            strmflow::metrics::record_background_error(
                                "scheduler",
                                "fallback_poll",
                            );
                            coord_bg.emit_log(
                                "ERROR",
                                "WebhookFallbackPoll",
                                format!("Webhook 兜底增量同步异常 ({}): {}", drive_id, err),
                            );
                        }
                    }
                }) {
                    last_drive_fallback.insert(d.drive_id.clone(), now);
                }
            }
        }

        // Auto-renew Google Watch channel 24h before expiration
        if should_renew_watch_channel(&d, now_epoch_ms) {
            if cfg.server.public_url.starts_with("https://") {
                let coord_bg = coord.clone();
                let drive_id = d.drive_id.clone();
                let public_url = cfg.server.public_url.clone();
                let gd_webhook_path = cfg.server.gd_webhook_path.clone();
                let gd_webhook_secret = cfg.server.gd_webhook_secret.clone();
                let key = format!("watch_renew:{}", drive_id);
                in_flight.spawn_if_idle_on(key, scheduled_tasks, async move {
                    let _ = renew_drive_watch_channel_scheduled(
                        &coord_bg,
                        &drive_id,
                        &public_url,
                        &gd_webhook_path,
                        &gd_webhook_secret,
                    )
                    .await;
                });
            } else {
                let coord_bg = coord.clone();
                let drive_id = d.drive_id.clone();
                let drive_name = d.drive_name.clone();
                let public_url = cfg.server.public_url.clone();
                let key = format!("watch_non_https:{}", drive_id);
                in_flight.spawn_if_idle_on(key, scheduled_tasks, async move {
                    coord_bg
                        .report_watch_non_https_skipped(&drive_id, &drive_name, &public_url)
                        .await;
                });
            }
        }
    }
}
