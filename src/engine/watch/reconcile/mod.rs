mod reregister;
mod state;
mod stop;

use crate::engine::SyncCoordinator;
use std::sync::Arc;

use self::reregister::reregister_active_watch_channels;
use self::state::WatchReconcileRunningGuard;
use self::stop::stop_inactive_watch_channels;

pub(in crate::engine) use self::state::WatchReconcileLoopState;
pub use self::state::WatchReconcileReport;
#[cfg(test)]
pub(super) use self::stop::stop_drive_watch_channel_for_reconcile;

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
