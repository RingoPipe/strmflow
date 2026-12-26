use super::channel::{WatchRenewalMode, WatchWebhookConfig};
use super::throttle::{
    check_or_reset_throttle, clear_throttle, record_terminal_suppression, record_transient_failure,
    WatchDriveFingerprint,
};
use crate::engine::SyncCoordinator;
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::{anyhow, Result};
use std::time::Instant;

pub(super) enum LoadedWatchTarget {
    Found(Box<(DriveRecord, GoogleAccount)>),
    MissingDrive,
    MissingAccount {
        drive: Box<DriveRecord>,
        account_id: String,
    },
}

pub(super) enum PreparedWatchRenewal {
    Ready {
        drive: Box<DriveRecord>,
        acc: Box<GoogleAccount>,
        fingerprint: WatchDriveFingerprint,
    },
    Skipped,
}

pub(super) async fn load_watch_renewal_target(
    coord: &SyncCoordinator,
    drive_id: &str,
    enforce_throttle: bool,
) -> Result<LoadedWatchTarget> {
    // Reload fresh drive state right before renewing so we use the latest
    // start_page_token and abort if the watch channel was stopped or
    // already renewed by an API call.
    let drive_id_owned = drive_id.to_string();
    match coord
        .db
        .run_blocking(move |db| {
            let Some(fresh_drive) = db.get_drive(&drive_id_owned)? else {
                return Ok(LoadedWatchTarget::MissingDrive);
            };
            let watch_acc_id = fresh_drive.effective_watch_account_id().to_string();
            let Some(acc) = db.get_account(&watch_acc_id)? else {
                return Ok(LoadedWatchTarget::MissingAccount {
                    drive: Box::new(fresh_drive),
                    account_id: watch_acc_id,
                });
            };
            Ok(LoadedWatchTarget::Found(Box::new((fresh_drive, acc))))
        })
        .await
    {
        Ok(target) => Ok(target),
        Err(err) => {
            if enforce_throttle {
                let delay = record_transient_failure(coord, drive_id, None, None, Instant::now());
                tracing::error!(
                    drive_id = %drive_id,
                    retry_after_secs = delay.as_secs(),
                    error = %err,
                    "Failed to load drive/account state for watch channel renewal"
                );
            } else {
                tracing::error!(
                    drive_id = %drive_id,
                    error = %err,
                    "Failed to load drive/account state for watch channel renewal"
                );
            }
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("读取网盘 '{}' Webhook 续期状态失败: {}", drive_id, err),
            );
            coord
                .report_watch_renewal_failure(drive_id, drive_id, &err.to_string())
                .await;
            Err(err)
        }
    }
}

pub(super) fn prepare_watch_renewal_target(
    coord: &SyncCoordinator,
    drive_id: &str,
    webhook: WatchWebhookConfig<'_>,
    mode: WatchRenewalMode,
    loaded: LoadedWatchTarget,
) -> Result<PreparedWatchRenewal> {
    let enforce_throttle = mode.enforce_throttle();
    let fresh_now_ms = chrono::Utc::now().timestamp_millis();
    let (fresh_drive, acc) = match loaded {
        LoadedWatchTarget::Found(pair) => *pair,
        LoadedWatchTarget::MissingDrive => {
            clear_throttle(coord, drive_id);
            coord.clear_watch_health(drive_id);
            tracing::warn!(
                drive_id = %drive_id,
                "Watch channel renewal aborted: drive record not found"
            );
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("网盘 '{}' 不存在，无法续期 Webhook 通道", drive_id),
            );
            return Err(anyhow!("网盘 '{}' 不存在", drive_id));
        }
        LoadedWatchTarget::MissingAccount { drive, account_id } => {
            if !mode.matches_target(&drive, fresh_now_ms) {
                clear_throttle(coord, drive_id);
                return Ok(PreparedWatchRenewal::Skipped);
            }
            let fingerprint = webhook.fingerprint(&drive);
            if enforce_throttle
                && check_or_reset_throttle(coord, drive_id, &fingerprint, Instant::now())
            {
                return Ok(PreparedWatchRenewal::Skipped);
            }
            if enforce_throttle {
                let ttl = record_terminal_suppression(coord, drive_id, fingerprint, Instant::now());
                tracing::warn!(
                    drive_id = %drive_id,
                    account_id = %account_id,
                    retry_after_secs = ttl.as_secs(),
                    "Watch channel renewal aborted: watch account record not found; suppressing retries until config changes or ceiling expires"
                );
            } else {
                tracing::warn!(
                    drive_id = %drive_id,
                    account_id = %account_id,
                    "Watch channel renewal aborted: watch account record not found"
                );
            }
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "网盘 '{}' 绑定的 Watch 账号 '{}' 不存在，无法续期 Webhook 通道",
                    drive.drive_name, account_id
                ),
            );
            let reason = format!(
                "网盘 '{}' 绑定的 Watch 账号 '{}' 不存在",
                drive_id, account_id
            );
            coord.notify_watch_failure_async(&drive.drive_id, &drive.drive_name, &reason);
            return Err(anyhow!(reason));
        }
    };

    if !mode.matches_target(&fresh_drive, fresh_now_ms) {
        clear_throttle(coord, drive_id);
        return Ok(PreparedWatchRenewal::Skipped);
    }
    let fingerprint = webhook.fingerprint(&fresh_drive);
    if enforce_throttle && check_or_reset_throttle(coord, drive_id, &fingerprint, Instant::now()) {
        return Ok(PreparedWatchRenewal::Skipped);
    }
    if fresh_drive.start_page_token.trim().is_empty() {
        if enforce_throttle {
            let ttl = record_terminal_suppression(coord, drive_id, fingerprint, Instant::now());
            tracing::warn!(
                drive_id = %fresh_drive.drive_id,
                retry_after_secs = ttl.as_secs(),
                "Watch channel renewal aborted: start_page_token is empty; suppressing retries until config changes or ceiling expires"
            );
        } else {
            tracing::warn!(
                drive_id = %fresh_drive.drive_id,
                "Watch channel renewal aborted: start_page_token is empty"
            );
        }
        crate::metrics::record_watch_renewal("error");
        coord.emit_log(
            "ERROR",
            "WatchRenew",
            format!(
                "网盘 '{}' 缺少有效变更游标 (start_page_token)，无法续期 Webhook 通道",
                fresh_drive.drive_name
            ),
        );
        let reason = format!(
            "网盘 '{}' 缺少有效变更游标 (start_page_token)",
            fresh_drive.drive_id
        );
        coord.notify_watch_failure_async(&fresh_drive.drive_id, &fresh_drive.drive_name, &reason);
        return Err(anyhow!(reason));
    }

    Ok(PreparedWatchRenewal::Ready {
        drive: Box::new(fresh_drive),
        acc: Box::new(acc),
        fingerprint,
    })
}
