use std::time::Duration;
use strmflow::engine::SyncCoordinator;
use strmflow::models::AppConfig;
use tokio::time::Instant;

use super::InFlightJobTracker;

pub(super) fn schedule_update_check(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    in_flight: &InFlightJobTracker,
    scheduled_tasks: &mut tokio::task::JoinSet<()>,
    now: Instant,
    last_update_check: &mut Option<Instant>,
) {
    // Periodic update check and idle-window auto-update (strictly same-channel).
    if !cfg.update.auto_check_enabled || coord.updater.is_applying() {
        return;
    }
    let interval_secs = cfg.update.check_interval_hours.clamp(1, 168) * 3600;
    let check_due = last_update_check
        .map(|ts| ts.elapsed() >= Duration::from_secs(interval_secs))
        .unwrap_or_else(|| coord.started_at.elapsed() >= Duration::from_secs(60));
    if !check_due {
        return;
    }

    let coord_bg = coord.clone();
    let cfg_bg = cfg.clone();
    if in_flight.spawn_if_idle_on("system_update_check", scheduled_tasks, async move {
        run_scheduled_update_check(coord_bg, cfg_bg).await;
    }) {
        *last_update_check = Some(now);
    }
}

async fn run_scheduled_update_check(coord_bg: SyncCoordinator, cfg_bg: AppConfig) {
    match coord_bg.updater.check_for_updates(&cfg_bg, None).await {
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
