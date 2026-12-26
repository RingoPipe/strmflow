use super::super::throttle::{clear_throttle, record_transient_failure, WatchDriveFingerprint};
use super::register::stop_watch_channel_interruptible;
use super::types::{WatchRenewalAttemptOutcome, WatchRenewalMode};
use crate::db::WatchChannelCas;
use crate::engine::SyncCoordinator;
use crate::gdrive::WatchRegistration;
use crate::models::{DriveRecord, GoogleAccount};
use anyhow::Result;
use std::time::Instant;

async fn stop_watch_channel_best_effort(
    coord: &SyncCoordinator,
    acc: &GoogleAccount,
    fresh_drive: &DriveRecord,
    channel_id: &str,
    resource_id: &str,
    tracing_context: &str,
    ui_action: &str,
) {
    if let Some(Err(stop_err)) =
        stop_watch_channel_interruptible(coord, acc, channel_id, resource_id).await
    {
        tracing::warn!(
            drive_id = %fresh_drive.drive_id,
            channel_id = %channel_id,
            error = %stop_err,
            "{}",
            tracing_context
        );
        coord.emit_log(
            "WARN",
            "WatchRenew",
            format!(
                "网盘 '{}' {}: {}",
                fresh_drive.drive_name, ui_action, stop_err
            ),
        );
    }
}

pub(super) async fn commit_renewed_watch_channel(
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
            stop_watch_channel_best_effort(
                coord,
                acc,
                fresh_drive,
                &reg.channel_id,
                &reg.resource_id,
                "Failed to stop orphaned renewed watch channel",
                "清理并发冲突的 Webhook 续期通道失败",
            )
            .await;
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
            coord
                .report_watch_renewal_failure(
                    &fresh_drive.drive_id,
                    &fresh_drive.drive_name,
                    &err.to_string(),
                )
                .await;
            stop_watch_channel_best_effort(
                coord,
                acc,
                fresh_drive,
                &reg.channel_id,
                &reg.resource_id,
                "Failed to stop leaked renewed watch channel",
                "回滚清理泄漏的 Webhook 通道失败",
            )
            .await;
            return Err(err);
        }
    }

    if !old_channel_id.is_empty() && !old_resource_id.is_empty() && old_channel_id != reg.channel_id
    {
        stop_watch_channel_best_effort(
            coord,
            acc,
            fresh_drive,
            &old_channel_id,
            &old_resource_id,
            "Failed to stop replaced watch channel after renewal",
            "旧 Webhook 通道清理失败（新通道已生效）",
        )
        .await;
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
    coord
        .report_watch_renewal_recovered(&fresh_drive.drive_id, &fresh_drive.drive_name)
        .await;
    Ok(WatchRenewalAttemptOutcome::Renewed)
}
