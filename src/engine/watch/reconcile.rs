use super::channel::{
    stop_watch_channel_interruptible, try_renew_drive_watch_channel_inner,
    WatchRenewalAttemptOutcome, WatchRenewalMode, WatchRenewalOutcome, WatchWebhookConfig,
};
use super::throttle::clear_throttle;
use super::WATCH_RECONCILE_CONCURRENCY;
use crate::engine::SyncCoordinator;
use crate::models::DriveRecord;
use anyhow::Result;
use futures::stream::{self, StreamExt};
use parking_lot::Mutex;
use std::sync::Arc;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WatchReconcileReport {
    pub reregistered: usize,
    pub stopped: usize,
    pub failed: usize,
}

#[derive(Default)]
pub(in crate::engine) struct WatchReconcileLoopState {
    running: bool,
    pending: bool,
}

struct WatchReconcileRunningGuard {
    state: Arc<Mutex<WatchReconcileLoopState>>,
    armed: bool,
}

impl WatchReconcileRunningGuard {
    fn new(state: Arc<Mutex<WatchReconcileLoopState>>) -> Self {
        Self { state, armed: true }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for WatchReconcileRunningGuard {
    fn drop(&mut self) {
        if self.armed {
            let mut state = self.state.lock();
            state.running = false;
            state.pending = false;
        }
    }
}

async fn try_reconcile_drive_watch_channel(
    coord: &SyncCoordinator,
    drive_id: &str,
    webhook: WatchWebhookConfig<'_>,
) -> Result<WatchRenewalOutcome> {
    for attempt in 0..2 {
        if coord.is_shutting_down() {
            return Ok(WatchRenewalOutcome::Skipped);
        }
        match try_renew_drive_watch_channel_inner(
            coord,
            drive_id,
            webhook,
            WatchRenewalMode::ForceActive,
        )
        .await?
        {
            WatchRenewalAttemptOutcome::Renewed => return Ok(WatchRenewalOutcome::Renewed),
            WatchRenewalAttemptOutcome::Skipped => return Ok(WatchRenewalOutcome::Skipped),
            WatchRenewalAttemptOutcome::CasConflict => {
                if attempt == 0 && !coord.is_shutting_down() {
                    let still_active = coord
                        .db
                        .get_drive(drive_id)
                        .await?
                        .is_some_and(|d| !d.watch_channel_id.is_empty());
                    if still_active {
                        tracing::info!(
                            drive_id = %drive_id,
                            "Retrying forced watch reconciliation once after concurrent channel update"
                        );
                        continue;
                    }
                }
                return Ok(WatchRenewalOutcome::Skipped);
            }
        }
    }
    Ok(WatchRenewalOutcome::Skipped)
}

pub(super) async fn stop_drive_watch_channel_for_reconcile(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<bool> {
    if coord.is_shutting_down() {
        return Ok(false);
    }
    let drive_id_owned = drive_id.to_string();
    let cleared_opt = coord
        .db
        .run_blocking_write(move |db| {
            let live_cfg = db.load_config()?;
            if live_cfg.server.public_url.trim().starts_with("https://") {
                return Ok(None);
            }
            let Some(outcome) = db.clear_drive_watch_channel(&drive_id_owned)? else {
                return Ok(None);
            };
            let acc = outcome
                .cleared_watch
                .as_ref()
                .and_then(|c| db.get_account(&c.account_id).ok().flatten());
            Ok(Some((outcome.drive, outcome.cleared_watch, acc)))
        })
        .await?;

    let Some((drive, cleared_watch, acc_opt)) = cleared_opt else {
        return Ok(false);
    };
    clear_throttle(coord, drive_id);
    let Some(cleared) = cleared_watch else {
        return Ok(false);
    };
    if let Some(acc) = acc_opt {
        if let Some(Err(stop_err)) =
            stop_watch_channel_interruptible(coord, &acc, &cleared.channel_id, &cleared.resource_id)
                .await
        {
            tracing::warn!(
                drive_id = %drive.drive_id,
                channel_id = %cleared.channel_id,
                error = %stop_err,
                "Failed to stop Google Drive watch channel while clearing inactive webhook config"
            );
            coord.emit_log(
                "WARN",
                "WatchRenew",
                format!(
                    "公网 HTTPS 域名已失效，网盘 '{}' 本地 Watch 状态已清除，但停止旧通道失败: {}",
                    drive.drive_name, stop_err
                ),
            );
        }
    }
    coord.emit_log(
        "INFO",
        "WatchRenew",
        format!(
            "公网 HTTPS 域名已清空或改为非 HTTPS，已自动停止网盘 '{}' 的 Watch 通道",
            drive.drive_name
        ),
    );
    Ok(true)
}

async fn reregister_active_watch_channels(
    coord: &SyncCoordinator,
    drives: Vec<DriveRecord>,
    public_url: String,
    gd_webhook_path: String,
    gd_webhook_secret: String,
) -> WatchReconcileReport {
    let mut report = WatchReconcileReport::default();
    let active_drive_ids: Vec<String> = drives
        .into_iter()
        .filter(|d| !d.watch_channel_id.is_empty())
        .map(|d| d.drive_id)
        .collect();
    if active_drive_ids.is_empty() {
        return report;
    }
    let outcomes = stream::iter(active_drive_ids)
        .map(|drive_id| {
            let coord = coord.clone();
            let public_url = public_url.clone();
            let gd_webhook_path = gd_webhook_path.clone();
            let gd_webhook_secret = gd_webhook_secret.clone();
            async move {
                if coord.is_shutting_down() {
                    return Ok(WatchRenewalOutcome::Skipped);
                }
                let webhook = WatchWebhookConfig {
                    public_url: &public_url,
                    gd_webhook_path: &gd_webhook_path,
                    gd_webhook_secret: &gd_webhook_secret,
                };
                try_reconcile_drive_watch_channel(&coord, &drive_id, webhook).await
            }
        })
        .buffer_unordered(WATCH_RECONCILE_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
    for outcome in outcomes {
        match outcome {
            Ok(WatchRenewalOutcome::Renewed) => report.reregistered += 1,
            Ok(WatchRenewalOutcome::Skipped) => {}
            Err(_) => report.failed += 1,
        }
    }
    report
}

async fn stop_inactive_watch_channels(
    coord: &SyncCoordinator,
    drives: Vec<DriveRecord>,
) -> WatchReconcileReport {
    let mut report = WatchReconcileReport::default();
    let active_drive_ids: Vec<String> = drives
        .into_iter()
        .filter(|d| !d.watch_channel_id.is_empty() || !d.watch_resource_id.is_empty())
        .map(|d| d.drive_id)
        .collect();
    if active_drive_ids.is_empty() {
        return report;
    }
    let outcomes = stream::iter(active_drive_ids)
        .map(|drive_id| {
            let coord = coord.clone();
            async move {
                if coord.is_shutting_down() {
                    return Ok(false);
                }
                let res = stop_drive_watch_channel_for_reconcile(&coord, &drive_id).await;
                if let Err(ref err) = res {
                    tracing::error!(
                        drive_id = %drive_id,
                        error = %err,
                        "Failed to stop active watch channel after public_url became non-HTTPS"
                    );
                }
                res
            }
        })
        .buffer_unordered(WATCH_RECONCILE_CONCURRENCY)
        .collect::<Vec<_>>()
        .await;
    for outcome in outcomes {
        match outcome {
            Ok(true) => report.stopped += 1,
            Ok(false) => {}
            Err(_) => report.failed += 1,
        }
    }
    report
}

/// Reconciles all drives with active watch channels after webhook configuration changes.
/// When `server.public_url` starts with `https://`, re-registers active channels using the
/// register-before-stop CAS path; otherwise stops active channels and clears stored metadata.
pub async fn reconcile_active_watch_channels(coord: &SyncCoordinator) -> WatchReconcileReport {
    if coord.is_shutting_down() {
        return WatchReconcileReport::default();
    }
    let cfg = match coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                component = "watch_reconcile",
                kind = "load_config",
                error = %err,
                "Watch channel reconciliation failed to load config"
            );
            crate::metrics::record_background_error("watch_reconcile", "load_config");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "Webhook 配置变更后同步 Watch 通道失败（加载配置异常）: {}",
                    err
                ),
            );
            return WatchReconcileReport::default();
        }
    };
    let drives = match coord.db.list_drives().await {
        Ok(drives) => drives,
        Err(err) => {
            tracing::error!(
                component = "watch_reconcile",
                kind = "list_drives",
                error = %err,
                "Watch channel reconciliation failed to list drives"
            );
            crate::metrics::record_background_error("watch_reconcile", "list_drives");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "Webhook 配置变更后同步 Watch 通道失败（读取网盘列表异常）: {}",
                    err
                ),
            );
            return WatchReconcileReport::default();
        }
    };

    let public_url = cfg.server.public_url.trim().to_string();
    if public_url.starts_with("https://") {
        reregister_active_watch_channels(
            coord,
            drives,
            public_url,
            cfg.server.gd_webhook_path,
            cfg.server.gd_webhook_secret,
        )
        .await
    } else {
        stop_inactive_watch_channels(coord, drives).await
    }
}

/// Schedules background watch channel reconciliation with single-flight coalescing per
/// `SyncCoordinator`. Rapid config updates never overlap and always trigger one follow-up pass
/// against the latest persisted configuration after an in-flight pass finishes.
pub fn schedule_watch_reconciliation(coord: &SyncCoordinator) -> bool {
    if coord.is_shutting_down() {
        return false;
    }
    {
        let mut state = coord.watch_reconcile_state.lock();
        if state.running {
            state.pending = true;
            return true;
        }
        state.running = true;
        state.pending = false;
    }

    let coord_bg = coord.clone();
    let spawned = coord.spawn_background_task(async move {
        let mut guard =
            WatchReconcileRunningGuard::new(Arc::clone(&coord_bg.watch_reconcile_state));
        loop {
            if coord_bg.is_shutting_down() {
                break;
            }
            let report = reconcile_active_watch_channels(&coord_bg).await;
            if report.failed > 0 {
                tracing::warn!(
                    reregistered = report.reregistered,
                    stopped = report.stopped,
                    failed = report.failed,
                    "Background watch channel reconciliation completed with failures"
                );
                coord_bg.emit_log(
                    "WARN",
                    "WatchRenew",
                    format!(
                        "Webhook 配置变更后 Watch 通道同步完成（已重注册 {}，已停止 {}，失败 {}）",
                        report.reregistered, report.stopped, report.failed
                    ),
                );
            }
            let mut state = coord_bg.watch_reconcile_state.lock();
            if state.pending && !coord_bg.is_shutting_down() {
                state.pending = false;
                continue;
            }
            state.running = false;
            state.pending = false;
            guard.disarm();
            break;
        }
    });

    if !spawned {
        let mut state = coord.watch_reconcile_state.lock();
        state.running = false;
        state.pending = false;
    }
    spawned
}
