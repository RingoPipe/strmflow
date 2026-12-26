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
    let existing_task_ids: HashSet<&str> = tasks.iter().map(|t| t.id.as_str()).collect();
    state
        .last_task_poll
        .retain(|id, _| existing_task_ids.contains(id.as_str()));
    state
        .last_task_full
        .retain(|id, _| existing_task_ids.contains(id.as_str()));

    let drive_supports_incremental = |drive_id: &str| {
        drives.iter().any(|d| {
            d.drive_id == drive_id && d.provider_type.capabilities().supports_incremental_cursor
        })
    };
    // Per-task interval incremental polling and periodic full tree sync
    let mut drives_to_poll_now: Vec<(String, Vec<String>)> = Vec::new();
    for t in tasks.iter().filter(|t| t.enabled) {
        if t.poll_interval_seconds >= 30
            && !t.drive_id.is_empty()
            && drive_supports_incremental(&t.drive_id)
        {
            let due = state
                .last_task_poll
                .get(&t.id)
                .map(|ts| {
                    now.saturating_duration_since(*ts)
                        >= Duration::from_secs(t.poll_interval_seconds)
                })
                .unwrap_or(true);
            if due {
                if let Some((_, due_tasks)) = drives_to_poll_now
                    .iter_mut()
                    .find(|(did, _)| did == &t.drive_id)
                {
                    due_tasks.push(t.id.clone());
                } else {
                    drives_to_poll_now.push((t.drive_id.clone(), vec![t.id.clone()]));
                }
            }
        }
        if t.full_sync_interval_hours > 0 {
            let full_interval =
                Duration::from_secs(t.full_sync_interval_hours.saturating_mul(3600));
            let due = state
                .last_task_full
                .get(&t.id)
                .map(|ts| now.saturating_duration_since(*ts) >= full_interval)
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

    for (did, due_task_ids) in drives_to_poll_now {
        let coord_bg = coord.clone();
        let key = format!("inc_poll:{}", did);
        if in_flight.spawn_if_idle_on(key, scheduled_tasks, async move {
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
        }) {
            for task_id in due_task_ids {
                state.last_task_poll.insert(task_id, now);
            }
        }
    }
}

pub(super) fn is_valid_https_public_url(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.chars().any(char::is_control)
        || trimmed
            .get(..9)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("https:///"))
    {
        return false;
    }
    reqwest::Url::parse(trimmed)
        .ok()
        .is_some_and(|u| u.scheme() == "https" && u.host_str().is_some())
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
    let now_epoch_ms = chrono::Utc::now().timestamp_millis();
    let active_watch_ids: HashSet<String> = drives
        .iter()
        .filter(|d| !d.watch_channel_id.is_empty())
        .map(|d| d.drive_id.clone())
        .collect();
    last_drive_fallback.retain(|drive_id, _| active_watch_ids.contains(drive_id));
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
                .map(|ts| now.saturating_duration_since(*ts) >= Duration::from_secs(fallback_secs))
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
            if is_valid_https_public_url(&cfg.server.public_url) {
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

#[cfg(test)]
mod tests {
    use super::{
        is_valid_https_public_url, schedule_task_syncs, schedule_watch_drive_maintenance,
        SyncScheduleState,
    };
    use crate::app::scheduler::in_flight::InFlightJobTracker;
    use std::collections::HashMap;
    use std::time::Duration;
    use strmflow::db::Database;
    use strmflow::engine::SyncCoordinator;
    use strmflow::gdrive::GoogleDriveHub;
    use strmflow::integrations::IntegrationDispatcher;
    use strmflow::models::{AppConfig, DriveRecord, SyncTask};
    use tokio::time::Instant;

    fn make_coord(tmp: &tempfile::TempDir, name: &str) -> SyncCoordinator {
        let db = Database::open(&tmp.path().join(name)).unwrap();
        SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled()
    }

    fn make_drive(
        drive_id: &str,
        watch_channel_id: &str,
        watch_expiration: Option<i64>,
    ) -> DriveRecord {
        DriveRecord {
            drive_id: drive_id.to_string(),
            account_id: "acc1".to_string(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".to_string(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: format!("Drive {drive_id}"),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok1".to_string(),
            watch_channel_id: watch_channel_id.to_string(),
            watch_resource_id: if watch_channel_id.is_empty() {
                String::new()
            } else {
                "res1".to_string()
            },
            watch_expiration,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            provider_type: Default::default(),
            provider_config_json: "{}".to_string(),
        }
    }

    fn make_task(id: &str, drive_id: &str, poll_secs: u64, full_hours: u64) -> SyncTask {
        SyncTask {
            id: id.to_string(),
            name: format!("Task {id}"),
            enabled: true,
            drive_id: drive_id.to_string(),
            poll_interval_seconds: poll_secs,
            full_sync_interval_hours: full_hours,
            ..SyncTask::default()
        }
    }

    #[tokio::test]
    async fn schedule_task_syncs_deduplicates_polls_defers_boot_full_sync_and_prunes_deleted() {
        let tmp = tempfile::TempDir::new().unwrap();
        let coord = make_coord(&tmp, "sync_jobs_tasks.db");
        let in_flight = InFlightJobTracker::default();
        let mut tasks_set = tokio::task::JoinSet::new();
        let mut state = SyncScheduleState::default();
        let t0 = Instant::now();

        // Seed stale entries for a deleted task to verify pruning.
        state.last_task_poll.insert("deleted-task".to_string(), t0);
        state.last_task_full.insert("deleted-task".to_string(), t0);

        let drives = vec![make_drive("drv1", "", None)];
        let mut disabled = make_task("t-disabled", "drv1", 60, 1);
        disabled.enabled = false;
        let short_poll = make_task("t-short", "drv1", 29, 0);
        let t1 = make_task("t1", "drv1", 60, 2);
        let t2 = make_task("t2", "drv1", 60, u64::MAX);
        let tasks = vec![disabled, short_poll, t1, t2];

        // First tick: t1 and t2 share drv1 -> single inc_poll spawned; full sync deferred on boot.
        schedule_task_syncs(
            &coord,
            &tasks,
            &drives,
            &in_flight,
            &mut tasks_set,
            t0,
            &mut state,
        );
        assert!(!state.last_task_poll.contains_key("deleted-task"));
        assert!(!state.last_task_full.contains_key("deleted-task"));
        assert!(!state.last_task_poll.contains_key("t-disabled"));
        assert!(!state.last_task_poll.contains_key("t-short"));
        assert_eq!(state.last_task_poll.get("t1"), Some(&t0));
        assert_eq!(state.last_task_poll.get("t2"), Some(&t0));
        assert_eq!(state.last_task_full.get("t1"), Some(&t0));
        assert_eq!(state.last_task_full.get("t2"), Some(&t0));
        assert_eq!(tasks_set.len(), 1);

        // Second tick at t0 + 60s while inc_poll:drv1 is still held in-flight does not advance last_task_poll.
        let t1_tick = t0 + Duration::from_secs(60);
        in_flight.active.lock().insert("inc_poll:drv1".to_string());
        schedule_task_syncs(
            &coord,
            &tasks,
            &drives,
            &in_flight,
            &mut tasks_set,
            t1_tick,
            &mut state,
        );
        assert_eq!(state.last_task_poll.get("t1"), Some(&t0));
        in_flight.active.lock().remove("inc_poll:drv1");

        // Abort initial poll and advance 2h -> full sync for t1 fires, u64::MAX for t2 does not overflow.
        tasks_set.abort_all();
        while tasks_set.join_next().await.is_some() {}
        let t_two_hours = t0 + Duration::from_secs(2 * 3600);
        schedule_task_syncs(
            &coord,
            &tasks,
            &drives,
            &in_flight,
            &mut tasks_set,
            t_two_hours,
            &mut state,
        );
        assert_eq!(state.last_task_full.get("t1"), Some(&t_two_hours));
        assert_eq!(state.last_task_full.get("t2"), Some(&t0));
        assert_eq!(tasks_set.len(), 2);

        tasks_set.abort_all();
        while tasks_set.join_next().await.is_some() {}
    }

    #[tokio::test]
    async fn schedule_watch_drive_maintenance_prunes_and_respects_fallback_and_https_guard() {
        let tmp = tempfile::TempDir::new().unwrap();
        let coord = make_coord(&tmp, "sync_jobs_watch.db");
        let in_flight = InFlightJobTracker::default();
        let mut tasks_set = tokio::task::JoinSet::new();
        let mut last_fallback = HashMap::new();
        let t0 = Instant::now();
        last_fallback.insert("stale-drv".to_string(), t0);

        let now_ms = chrono::Utc::now().timestamp() * 1000;
        let expiring_drive = make_drive("drv-watch", "ch-1", Some(now_ms + 3600 * 1000));
        let unwatched_drive = make_drive("drv-plain", "", None);

        let mut cfg = AppConfig::default();
        cfg.server.fallback_poll_minutes = 5;
        cfg.server.public_url = "http://insecure.example.com".to_string();

        // First tick seeds fallback timestamp without firing fallback, prunes stale-drv,
        // and schedules non-HTTPS watch skip notice for the expiring channel.
        schedule_watch_drive_maintenance(
            &coord,
            &cfg,
            vec![expiring_drive.clone(), unwatched_drive.clone()],
            &in_flight,
            &mut tasks_set,
            t0,
            &mut last_fallback,
        );
        assert!(!last_fallback.contains_key("stale-drv"));
        assert!(!last_fallback.contains_key("drv-plain"));
        assert_eq!(last_fallback.get("drv-watch"), Some(&t0));
        assert_eq!(tasks_set.len(), 1);

        tasks_set.abort_all();
        while tasks_set.join_next().await.is_some() {}

        // After 5 minutes with non-expiring watch, fallback poll fires and advances timestamp.
        let healthy_watch = make_drive("drv-watch", "ch-1", Some(now_ms + 5 * 24 * 3600 * 1000));
        let t_due = t0 + Duration::from_secs(5 * 60);
        schedule_watch_drive_maintenance(
            &coord,
            &cfg,
            vec![healthy_watch],
            &in_flight,
            &mut tasks_set,
            t_due,
            &mut last_fallback,
        );
        assert_eq!(last_fallback.get("drv-watch"), Some(&t_due));
        assert_eq!(tasks_set.len(), 1);

        tasks_set.abort_all();
        while tasks_set.join_next().await.is_some() {}
    }

    #[test]
    fn is_valid_https_public_url_accepts_valid_https_and_rejects_malformed() {
        assert!(is_valid_https_public_url("https://strmflow.example.com"));
        assert!(is_valid_https_public_url(
            "  HTTPS://strmflow.example.com:8443/base  "
        ));

        for invalid in [
            "",
            "   ",
            "http://strmflow.example.com",
            "https://",
            "https:///only-path",
            "https://example.com\nInjected: 1",
            "ftp://example.com",
            "not-a-url",
        ] {
            assert!(
                !is_valid_https_public_url(invalid),
                "expected {invalid:?} to be rejected as public HTTPS URL"
            );
        }
    }
}
