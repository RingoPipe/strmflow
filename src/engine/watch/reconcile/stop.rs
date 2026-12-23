use super::super::channel::stop_watch_channel_interruptible;
use super::super::throttle::clear_throttle;
use super::super::WATCH_RECONCILE_CONCURRENCY;
use super::WatchReconcileReport;
use crate::engine::SyncCoordinator;
use crate::models::DriveRecord;
use anyhow::Result;
use futures::stream::{self, StreamExt};

pub(in crate::engine::watch) async fn stop_drive_watch_channel_for_reconcile(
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

pub(super) async fn stop_inactive_watch_channels(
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
