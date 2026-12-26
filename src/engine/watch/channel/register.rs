use super::super::throttle::{
    classify_register_watch_error, record_terminal_suppression, record_transient_failure,
    WatchDriveFingerprint, WatchErrorClass,
};
use super::types::WatchWebhookConfig;
use crate::engine::{wait_for_shutdown, SyncCoordinator};
use crate::gdrive::WatchRegistration;
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::Result;
use std::time::Instant;

pub(in crate::engine::watch) async fn stop_watch_channel_interruptible(
    coord: &SyncCoordinator,
    acc: &GoogleAccount,
    channel_id: &str,
    resource_id: &str,
) -> Option<Result<()>> {
    if channel_id.is_empty() || resource_id.is_empty() {
        return Some(Ok(()));
    }
    let mut shutdown_rx = coord.shutdown_rx();
    let gdrive_drive = coord.gdrive.drive();
    tokio::select! {
        biased;
        _ = wait_for_shutdown(&mut shutdown_rx) => None,
        res = gdrive_drive.stop_watch_channel(acc, channel_id, resource_id) => Some(res),
    }
}

fn record_register_watch_failure(
    coord: &SyncCoordinator,
    fresh_drive: &DriveRecord,
    fingerprint: WatchDriveFingerprint,
    err: &anyhow::Error,
    enforce_throttle: bool,
) {
    if enforce_throttle {
        match classify_register_watch_error(err) {
            WatchErrorClass::Terminal => {
                let ttl = record_terminal_suppression(
                    coord,
                    &fresh_drive.drive_id,
                    fingerprint,
                    Instant::now(),
                );
                tracing::error!(
                    drive_id = %fresh_drive.drive_id,
                    retry_after_secs = ttl.as_secs(),
                    error = %err,
                    "Failed to register renewed Google Drive watch channel; suppressing retries until config changes or ceiling expires"
                );
            }
            WatchErrorClass::Transient { retry_after } => {
                let delay = record_transient_failure(
                    coord,
                    &fresh_drive.drive_id,
                    Some(fingerprint),
                    retry_after,
                    Instant::now(),
                );
                tracing::error!(
                    drive_id = %fresh_drive.drive_id,
                    retry_after_secs = delay.as_secs(),
                    error = %err,
                    "Failed to register renewed Google Drive watch channel; backing off before retry"
                );
            }
        }
    } else {
        tracing::error!(
            drive_id = %fresh_drive.drive_id,
            error = %err,
            "Failed to register renewed Google Drive watch channel"
        );
    }
    crate::metrics::record_watch_renewal("error");
    coord.emit_log(
        "ERROR",
        "WatchRenew",
        format!(
            "网盘 '{}' Webhook 通道续期注册失败: {}",
            fresh_drive.drive_name, err
        ),
    );
    coord.notify_watch_failure_async(
        &fresh_drive.drive_id,
        &fresh_drive.drive_name,
        &err.to_string(),
    );
}

pub(super) async fn register_replacement_watch_channel(
    coord: &SyncCoordinator,
    fresh_drive: &DriveRecord,
    acc: &GoogleAccount,
    webhook: WatchWebhookConfig<'_>,
    fingerprint: WatchDriveFingerprint,
    enforce_throttle: bool,
) -> Result<Option<WatchRegistration>> {
    let cb = webhook.callback_url();
    // Register and persist the replacement channel BEFORE stopping the old one
    // so transient network/API errors never leave the drive without an active Push channel.
    let mut shutdown_rx = coord.shutdown_rx();
    tokio::select! {
        biased;
        _ = wait_for_shutdown(&mut shutdown_rx) => {
            tracing::info!(
                drive_id = %fresh_drive.drive_id,
                "Watch channel renewal cancelled due to coordinator shutdown"
            );
            Ok(None)
        }
        res = async {
            if enforce_throttle {
                coord
                    .gdrive
                    .drive()
                    .register_watch_channel_for_scheduler(
                        acc,
                        &fresh_drive.drive_id,
                        fresh_drive.is_team_drive,
                        &fresh_drive.start_page_token,
                        &cb,
                        webhook.gd_webhook_secret,
                    )
                    .await
            } else {
                coord
                    .gdrive
                    .drive()
                    .register_watch_channel(
                        acc,
                        &fresh_drive.drive_id,
                        fresh_drive.is_team_drive,
                        &fresh_drive.start_page_token,
                        &cb,
                        webhook.gd_webhook_secret,
                    )
                    .await
            }
        } => match res {
            Ok(reg) => Ok(Some(reg)),
            Err(err) => {
                record_register_watch_failure(
                    coord,
                    fresh_drive,
                    fingerprint,
                    &err,
                    enforce_throttle,
                );
                Err(err)
            }
        }
    }
}
