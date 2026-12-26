use std::time::Duration;
use strmflow::engine::SyncCoordinator;
use strmflow::models::AppConfig;
use tokio::time::Instant;

use super::InFlightJobTracker;

pub(super) fn schedule_update_check(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    shutdown_rx: &tokio::sync::watch::Receiver<bool>,
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    now: Instant,
    last_update_check: &mut Option<Instant>,
) {
    // Periodic update check and idle-window auto-update (strictly same-channel).
    if !cfg.update.auto_check_enabled || coord.updater.is_applying() || *shutdown_rx.borrow() {
        return;
    }
    let interval_secs = cfg.update.check_interval_hours.clamp(1, 168) * 3600;
    let check_due = last_update_check
        .map(|ts| now.saturating_duration_since(ts) >= Duration::from_secs(interval_secs))
        .unwrap_or_else(|| coord.started_at.elapsed() >= Duration::from_secs(60));
    if !check_due {
        return;
    }

    let coord_bg = coord.clone();
    let cfg_bg = cfg.clone();
    let shutdown_bg = shutdown_rx.clone();
    if in_flight.spawn_if_idle_on("system_update_check", scheduled_tasks, async move {
        run_scheduled_update_check(coord_bg, cfg_bg, shutdown_bg).await;
    }) {
        *last_update_check = Some(now);
    }
}

async fn run_scheduled_update_check(
    coord_bg: SyncCoordinator,
    cfg_bg: AppConfig,
    mut shutdown_rx: tokio::sync::watch::Receiver<bool>,
) {
    let check_res = tokio::select! {
        biased;
        _ = shutdown_rx.wait_for(|&shutting_down| shutting_down) => return,
        res = coord_bg.updater.check_for_updates(&cfg_bg, None) => res,
    };
    if *shutdown_rx.borrow() {
        return;
    }
    match check_res {
        Ok(snap) => {
            let Some(ref latest) = snap.latest else {
                return;
            };
            if !latest.has_update {
                return;
            }
            let notify_key = format!("{}:{}", snap.effective_channel, latest.latest_version);
            if cfg_bg.update.notify_on_new_version
                && coord_bg.updater.should_notify_for(&notify_key)
            {
                let title = format!("StrmFlow 发现新版本 {}", latest.latest_version);
                let content = format!(
                    "当前版本：v{}（通道：{}）\n最新版本：{}\n发布页：{}",
                    snap.current_version,
                    snap.effective_channel,
                    latest.latest_version,
                    latest.release_url
                );
                let proxy_client = coord_bg.gdrive.get_client();
                let _ = coord_bg
                    .dispatcher
                    .broadcast_notification(
                        &cfg_bg,
                        &proxy_client,
                        "system_update",
                        &title,
                        &content,
                    )
                    .await;
            }
            if *shutdown_rx.borrow() {
                return;
            }
            if cfg_bg.update.auto_update_enabled
                && snap.can_self_update
                && snap.compose_drift_warning.is_none()
                && !coord_bg.has_active_work()
            {
                let coord_sd = coord_bg.clone();
                match coord_bg
                    .updater
                    .apply_update(
                        &cfg_bg,
                        None,
                        false,
                        false,
                        coord_bg.has_active_work(),
                        move || coord_sd.request_update_restart(),
                    )
                    .await
                {
                    Ok(res) => {
                        coord_bg.emit_log(
                            "SUCCESS",
                            "AutoUpdate",
                            format!(
                                "空闲自动更新已启动 ({}): {}",
                                res.target_version, res.message
                            ),
                        );
                    }
                    Err(err) => {
                        coord_bg.emit_log(
                            "WARN",
                            "AutoUpdate",
                            format!("空闲自动更新未执行: {}", err),
                        );
                    }
                }
            }
        }
        Err(err) => {
            tracing::warn!(
                component = "updater",
                kind = "scheduled_check",
                error = %err,
                "Scheduled update check failed"
            );
            strmflow::metrics::record_background_error("updater", "scheduled_check");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::schedule_update_check;
    use crate::app::scheduler::in_flight::InFlightJobTracker;
    use std::time::Duration;
    use strmflow::db::Database;
    use strmflow::engine::SyncCoordinator;
    use strmflow::gdrive::GoogleDriveHub;
    use strmflow::integrations::IntegrationDispatcher;
    use strmflow::models::AppConfig;
    use tokio::time::Instant;

    fn make_coord(tmp: &tempfile::TempDir) -> SyncCoordinator {
        let db = Database::open(&tmp.path().join("update_check.db")).unwrap();
        SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_disk_logging_disabled()
    }

    #[tokio::test]
    async fn schedule_update_check_respects_enabled_flag_boot_grace_clamp_and_in_flight() {
        let tmp = tempfile::TempDir::new().unwrap();
        let coord = make_coord(&tmp);
        let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
        let in_flight = InFlightJobTracker::default();
        let mut tasks = tokio::task::JoinSet::new();
        let t0 = Instant::now();

        // Disabled auto_check never schedules.
        let mut cfg = AppConfig::default();
        cfg.update.auto_check_enabled = false;
        let mut last_check = Some(t0);
        schedule_update_check(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t0 + Duration::from_secs(24 * 3600),
            &mut last_check,
        );
        assert!(tasks.is_empty());
        assert_eq!(last_check, Some(t0));

        // Enabled auto_check with last_check == None waits for 60s boot grace on fresh coordinator.
        cfg.update.auto_check_enabled = true;
        let mut fresh_last = None;
        schedule_update_check(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t0,
            &mut fresh_last,
        );
        assert!(tasks.is_empty());
        assert!(fresh_last.is_none());

        // check_interval_hours == 0 clamps to 1 hour.
        cfg.update.check_interval_hours = 0;
        let mut last_check = Some(t0);
        schedule_update_check(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t0 + Duration::from_secs(3599),
            &mut last_check,
        );
        assert!(tasks.is_empty());
        assert_eq!(last_check, Some(t0));

        // When system_update_check is already in flight, last_check does not advance.
        let t_one_hour = t0 + Duration::from_secs(3600);
        in_flight
            .active
            .lock()
            .insert("system_update_check".to_string());
        schedule_update_check(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t_one_hour,
            &mut last_check,
        );
        assert!(tasks.is_empty());
        assert_eq!(last_check, Some(t0));
        in_flight.active.lock().remove("system_update_check");

        // check_interval_hours > 168 clamps to 168 hours and spawns once elapsed.
        cfg.update.check_interval_hours = 500;
        schedule_update_check(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t0 + Duration::from_secs(168 * 3600 - 1),
            &mut last_check,
        );
        assert!(tasks.is_empty());

        let t_clamped_max = t0 + Duration::from_secs(168 * 3600);
        schedule_update_check(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t_clamped_max,
            &mut last_check,
        );
        assert_eq!(last_check, Some(t_clamped_max));
        assert_eq!(tasks.len(), 1);

        // Signalling shutdown cancels the in-flight update check and blocks new scheduling.
        let _ = shutdown_tx.send(true);
        tokio::time::timeout(Duration::from_secs(2), async {
            while tasks.join_next().await.is_some() {}
        })
        .await
        .expect("update check task should cancel promptly on shutdown");

        schedule_update_check(
            &coord,
            &cfg,
            &shutdown_rx,
            &in_flight,
            &mut tasks,
            t_clamped_max + Duration::from_secs(168 * 3600),
            &mut last_check,
        );
        assert!(tasks.is_empty());
        assert_eq!(last_check, Some(t_clamped_max));
    }
}
