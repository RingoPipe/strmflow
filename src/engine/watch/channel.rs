use super::renewal::should_renew_watch_channel;
use super::target::{
    load_watch_renewal_target, prepare_watch_renewal_target, PreparedWatchRenewal,
};
use super::throttle::{
    classify_register_watch_error, clear_throttle, is_pre_db_throttled,
    record_terminal_suppression, record_transient_failure, WatchDriveFingerprint, WatchErrorClass,
};
use crate::db::WatchChannelCas;
use crate::engine::{wait_for_shutdown, SyncCoordinator};
use crate::gdrive::WatchRegistration;
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::Result;
use std::time::Instant;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchRenewalOutcome {
    Renewed,
    Skipped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WatchRenewalAttemptOutcome {
    Renewed,
    Skipped,
    CasConflict,
}

impl WatchRenewalAttemptOutcome {
    pub(super) fn into_outcome(self) -> WatchRenewalOutcome {
        match self {
            Self::Renewed => WatchRenewalOutcome::Renewed,
            Self::Skipped | Self::CasConflict => WatchRenewalOutcome::Skipped,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WatchRenewalMode {
    DirectExpiring,
    ScheduledExpiring,
    ForceActive,
}

impl WatchRenewalMode {
    pub(super) fn enforce_throttle(self) -> bool {
        matches!(self, Self::ScheduledExpiring)
    }

    pub(super) fn matches_target(self, drive: &DriveRecord, now_epoch_ms: i64) -> bool {
        match self {
            Self::ForceActive => !drive.watch_channel_id.is_empty(),
            Self::DirectExpiring | Self::ScheduledExpiring => {
                should_renew_watch_channel(drive, now_epoch_ms)
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct WatchWebhookConfig<'a> {
    pub(super) public_url: &'a str,
    pub(super) gd_webhook_path: &'a str,
    pub(super) gd_webhook_secret: &'a str,
}

impl<'a> WatchWebhookConfig<'a> {
    fn callback_url(&self) -> String {
        format!(
            "{}/{}",
            self.public_url.trim_end_matches('/'),
            self.gd_webhook_path.trim_start_matches('/')
        )
    }

    pub(super) fn fingerprint(&self, drive: &DriveRecord) -> WatchDriveFingerprint {
        WatchDriveFingerprint::from_state(
            drive,
            self.public_url,
            self.gd_webhook_path,
            self.gd_webhook_secret,
        )
    }
}

pub(super) async fn stop_watch_channel_interruptible(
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
}

async fn register_replacement_watch_channel(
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

async fn commit_renewed_watch_channel(
    coord: &SyncCoordinator,
    fresh_drive: &DriveRecord,
    acc: &GoogleAccount,
    reg: WatchRegistration,
    fingerprint: WatchDriveFingerprint,
    mode: WatchRenewalMode,
) -> Result<WatchRenewalAttemptOutcome> {
    let enforce_throttle = mode.enforce_throttle();
    let drive_id = fresh_drive.drive_id.as_str();
    let old_channel_id = fresh_drive.watch_channel_id.clone();
    let old_resource_id = fresh_drive.watch_resource_id.clone();
    let expected_watch_account_id = fresh_drive.effective_watch_account_id().to_string();

    match coord
        .db
        .compare_and_swap_watch_channel(WatchChannelCas {
            drive_id: fresh_drive.drive_id.clone(),
            expected_channel_id: old_channel_id.clone(),
            expected_resource_id: old_resource_id.clone(),
            expected_watch_account_id,
            new_channel_id: reg.channel_id.clone(),
            new_resource_id: reg.resource_id.clone(),
            new_expiration: Some(reg.expiration_ms),
        })
        .await
    {
        Ok(true) => {
            clear_throttle(coord, drive_id);
        }
        Ok(false) => {
            clear_throttle(coord, drive_id);
            tracing::info!(
                drive_id = %fresh_drive.drive_id,
                new_channel_id = %reg.channel_id,
                "Watch renewal skipped after concurrent state change; stopping orphaned channel"
            );
            if let Some(Err(stop_err)) =
                stop_watch_channel_interruptible(coord, acc, &reg.channel_id, &reg.resource_id)
                    .await
            {
                tracing::warn!(
                    "Failed to stop orphaned renewed watch channel {} for drive {}: {}",
                    reg.channel_id,
                    fresh_drive.drive_id,
                    stop_err
                );
                coord.emit_log(
                    "WARN",
                    "WatchRenew",
                    format!(
                        "网盘 '{}' 清理并发冲突的 Webhook 续期通道失败: {}",
                        fresh_drive.drive_name, stop_err
                    ),
                );
            }
            return Ok(WatchRenewalAttemptOutcome::CasConflict);
        }
        Err(err) => {
            if enforce_throttle {
                let delay = record_transient_failure(
                    coord,
                    drive_id,
                    Some(fingerprint),
                    None,
                    Instant::now(),
                );
                tracing::warn!(
                    drive_id = %fresh_drive.drive_id,
                    retry_after_secs = delay.as_secs(),
                    error = %err,
                    "Failed to persist renewed watch channel for drive {}: {}",
                    fresh_drive.drive_id,
                    err
                );
            } else {
                tracing::warn!(
                    drive_id = %fresh_drive.drive_id,
                    error = %err,
                    "Failed to persist renewed watch channel for drive {}: {}",
                    fresh_drive.drive_id,
                    err
                );
            }
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "网盘 '{}' Webhook 续期通道写入数据库失败: {}",
                    fresh_drive.drive_name, err
                ),
            );
            if let Some(Err(stop_err)) =
                stop_watch_channel_interruptible(coord, acc, &reg.channel_id, &reg.resource_id)
                    .await
            {
                tracing::warn!(
                    "Failed to stop leaked renewed watch channel {} for drive {}: {}",
                    reg.channel_id,
                    fresh_drive.drive_id,
                    stop_err
                );
                coord.emit_log(
                    "WARN",
                    "WatchRenew",
                    format!(
                        "网盘 '{}' 回滚清理泄漏的 Webhook 通道失败: {}",
                        fresh_drive.drive_name, stop_err
                    ),
                );
            }
            return Err(err);
        }
    }

    if !old_channel_id.is_empty() && !old_resource_id.is_empty() && old_channel_id != reg.channel_id
    {
        if let Some(Err(stop_err)) =
            stop_watch_channel_interruptible(coord, acc, &old_channel_id, &old_resource_id).await
        {
            tracing::warn!(
                drive_id = %fresh_drive.drive_id,
                old_channel_id = %old_channel_id,
                error = %stop_err,
                "Failed to stop replaced watch channel after renewal"
            );
            coord.emit_log(
                "WARN",
                "WatchRenew",
                format!(
                    "网盘 '{}' 旧 Webhook 通道清理失败（新通道已生效）: {}",
                    fresh_drive.drive_name, stop_err
                ),
            );
        }
    }

    crate::metrics::record_watch_renewal("renewed");
    let success_msg = match mode {
        WatchRenewalMode::ForceActive => {
            format!(
                "Webhook 配置变更，网盘 '{}' Watch 通道已自动重新注册",
                fresh_drive.drive_name
            )
        }
        WatchRenewalMode::DirectExpiring | WatchRenewalMode::ScheduledExpiring => {
            format!("网盘 '{}' Webhook 通道已自动续期", fresh_drive.drive_name)
        }
    };
    coord.emit_log("SUCCESS", "WatchRenew", success_msg);
    Ok(WatchRenewalAttemptOutcome::Renewed)
}

pub(super) async fn try_renew_drive_watch_channel_inner(
    coord: &SyncCoordinator,
    drive_id: &str,
    webhook: WatchWebhookConfig<'_>,
    mode: WatchRenewalMode,
) -> Result<WatchRenewalAttemptOutcome> {
    let enforce_throttle = mode.enforce_throttle();
    if coord.is_shutting_down()
        || (enforce_throttle && is_pre_db_throttled(coord, drive_id, Instant::now()))
    {
        return Ok(WatchRenewalAttemptOutcome::Skipped);
    }

    let loaded = load_watch_renewal_target(coord, drive_id, enforce_throttle).await?;
    let PreparedWatchRenewal::Ready {
        drive: fresh_drive,
        acc,
        fingerprint,
    } = prepare_watch_renewal_target(coord, drive_id, webhook, mode, loaded)?
    else {
        return Ok(WatchRenewalAttemptOutcome::Skipped);
    };

    let Some(reg) = register_replacement_watch_channel(
        coord,
        &fresh_drive,
        &acc,
        webhook,
        fingerprint.clone(),
        enforce_throttle,
    )
    .await?
    else {
        return Ok(WatchRenewalAttemptOutcome::Skipped);
    };

    commit_renewed_watch_channel(coord, &fresh_drive, &acc, reg, fingerprint, mode).await
}
