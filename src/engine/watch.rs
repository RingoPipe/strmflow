use super::SyncCoordinator;
use crate::db::WatchChannelCas;
use crate::models::*;
use anyhow::{anyhow, Result};

pub const WATCH_RENEW_WINDOW_MS: i64 = 24 * 3600 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchRenewalOutcome {
    Renewed,
    Skipped,
}

enum LoadedWatchTarget {
    Found(Box<(DriveRecord, GoogleAccount)>),
    MissingDrive,
    MissingAccount {
        drive_name: String,
        account_id: String,
    },
}

pub fn should_renew_watch_channel(drive: &DriveRecord, now_epoch_ms: i64) -> bool {
    !drive.watch_channel_id.is_empty()
        && drive
            .watch_expiration
            .is_some_and(|exp_ms| exp_ms.saturating_sub(now_epoch_ms) < WATCH_RENEW_WINDOW_MS)
}

/// Attempts to renew a single drive's Google Drive Watch channel if it is within the 24-hour
/// renewal window, returning a structured `Result<WatchRenewalOutcome>` while logging all
/// failure causes and updating `strmflow_watch_renewals_total`.
pub async fn try_renew_drive_watch_channel(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> Result<WatchRenewalOutcome> {
    // Reload fresh drive state right before renewing so we use the latest
    // start_page_token and abort if the watch channel was stopped or
    // already renewed by an API call.
    let drive_id_owned = drive_id.to_string();
    let loaded = match coord
        .db
        .run_blocking(move |db| {
            let Some(fresh_drive) = db.get_drive(&drive_id_owned)? else {
                return Ok(LoadedWatchTarget::MissingDrive);
            };
            let watch_acc_id = fresh_drive.effective_watch_account_id().to_string();
            let Some(acc) = db.get_account(&watch_acc_id)? else {
                return Ok(LoadedWatchTarget::MissingAccount {
                    drive_name: fresh_drive.drive_name,
                    account_id: watch_acc_id,
                });
            };
            Ok(LoadedWatchTarget::Found(Box::new((fresh_drive, acc))))
        })
        .await
    {
        Ok(target) => target,
        Err(err) => {
            tracing::error!(
                drive_id = %drive_id,
                error = %err,
                "Failed to load drive/account state for watch channel renewal"
            );
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("读取网盘 '{}' Webhook 续期状态失败: {}", drive_id, err),
            );
            return Err(err);
        }
    };

    let (fresh_drive, acc) = match loaded {
        LoadedWatchTarget::Found(pair) => *pair,
        LoadedWatchTarget::MissingDrive => {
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
            return Err(anyhow!("drive '{}' not found", drive_id));
        }
        LoadedWatchTarget::MissingAccount {
            drive_name,
            account_id,
        } => {
            tracing::warn!(
                drive_id = %drive_id,
                account_id = %account_id,
                "Watch channel renewal aborted: watch account record not found"
            );
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "网盘 '{}' 绑定的 Watch 账号 '{}' 不存在，无法续期 Webhook 通道",
                    drive_name, account_id
                ),
            );
            return Err(anyhow!(
                "watch account '{}' for drive '{}' not found",
                account_id,
                drive_id
            ));
        }
    };

    let fresh_now_ms = chrono::Utc::now().timestamp() * 1000;
    if !should_renew_watch_channel(&fresh_drive, fresh_now_ms) {
        return Ok(WatchRenewalOutcome::Skipped);
    }
    let old_channel_id = fresh_drive.watch_channel_id.clone();
    let old_resource_id = fresh_drive.watch_resource_id.clone();
    let expected_watch_account_id = fresh_drive.effective_watch_account_id().to_string();
    let cb = format!(
        "{}/{}",
        public_url.trim_end_matches('/'),
        gd_webhook_path.trim_start_matches('/')
    );
    // Register and persist the replacement channel BEFORE stopping the old one
    // so transient network/API errors never leave the drive without an active Push channel.
    let reg = match coord
        .gdrive
        .register_watch_channel(
            &acc,
            &fresh_drive.drive_id,
            fresh_drive.is_team_drive,
            &fresh_drive.start_page_token,
            &cb,
            gd_webhook_secret,
        )
        .await
    {
        Ok(reg) => reg,
        Err(err) => {
            tracing::error!(
                drive_id = %fresh_drive.drive_id,
                error = %err,
                "Failed to register renewed Google Drive watch channel"
            );
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "网盘 '{}' Webhook 通道续期注册失败: {}",
                    fresh_drive.drive_name, err
                ),
            );
            return Err(err);
        }
    };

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
        Ok(true) => {}
        Ok(false) => {
            tracing::info!(
                drive_id = %fresh_drive.drive_id,
                new_channel_id = %reg.channel_id,
                "Watch renewal skipped after concurrent state change; stopping orphaned channel"
            );
            if !reg.channel_id.is_empty() && !reg.resource_id.is_empty() {
                if let Err(stop_err) = coord
                    .gdrive
                    .stop_watch_channel(&acc, &reg.channel_id, &reg.resource_id)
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
            }
            return Ok(WatchRenewalOutcome::Skipped);
        }
        Err(err) => {
            tracing::warn!(
                drive_id = %fresh_drive.drive_id,
                error = %err,
                "Failed to persist renewed watch channel for drive {}: {}",
                fresh_drive.drive_id,
                err
            );
            crate::metrics::record_watch_renewal("error");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!(
                    "网盘 '{}' Webhook 续期通道写入数据库失败: {}",
                    fresh_drive.drive_name, err
                ),
            );
            if !reg.channel_id.is_empty() && !reg.resource_id.is_empty() {
                if let Err(stop_err) = coord
                    .gdrive
                    .stop_watch_channel(&acc, &reg.channel_id, &reg.resource_id)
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
            }
            return Err(err);
        }
    }

    if !old_channel_id.is_empty() && !old_resource_id.is_empty() && old_channel_id != reg.channel_id
    {
        if let Err(stop_err) = coord
            .gdrive
            .stop_watch_channel(&acc, &old_channel_id, &old_resource_id)
            .await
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
    coord.emit_log(
        "SUCCESS",
        "WatchRenew",
        format!("网盘 '{}' Webhook 通道已自动续期", fresh_drive.drive_name),
    );
    Ok(WatchRenewalOutcome::Renewed)
}

/// Renews a single drive's Google Drive Watch channel if it is within the 24-hour renewal window.
/// Registers and persists the replacement channel BEFORE stopping the old one so transient
/// network/API errors never leave the drive without an active Push channel.
/// Returns `true` if the channel was renewed, `false` if skipped or failed.
pub async fn renew_drive_watch_channel(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> bool {
    matches!(
        try_renew_drive_watch_channel(
            coord,
            drive_id,
            public_url,
            gd_webhook_path,
            gd_webhook_secret
        )
        .await,
        Ok(WatchRenewalOutcome::Renewed)
    )
}

/// Runs a single synchronous pass over all drives to renew any watch channel within 24h of expiry.
/// Returns the number of channels renewed.
pub async fn renew_expiring_watch_channels(coord: &SyncCoordinator) -> usize {
    let cfg = match coord.db.load_config() {
        Ok(cfg) => cfg,
        Err(err) => {
            tracing::error!(
                component = "watch_renew",
                kind = "load_config",
                error = %err,
                "Watch channel renewal pass failed to load config"
            );
            crate::metrics::record_background_error("watch_renew", "load_config");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("Webhook 自动续期加载配置失败: {}", err),
            );
            return 0;
        }
    };
    if !cfg.server.public_url.starts_with("https://") {
        return 0;
    }
    let drives = match coord.db.list_drives().await {
        Ok(drives) => drives,
        Err(err) => {
            tracing::error!(
                component = "watch_renew",
                kind = "list_drives",
                error = %err,
                "Watch channel renewal pass failed to list drives"
            );
            crate::metrics::record_background_error("watch_renew", "list_drives");
            coord.emit_log(
                "ERROR",
                "WatchRenew",
                format!("Webhook 自动续期读取网盘列表失败: {}", err),
            );
            return 0;
        }
    };
    let now_epoch_ms = chrono::Utc::now().timestamp() * 1000;
    let mut renewed = 0usize;
    for d in drives {
        if should_renew_watch_channel(&d, now_epoch_ms)
            && renew_drive_watch_channel(
                coord,
                &d.drive_id,
                &cfg.server.public_url,
                &cfg.server.gd_webhook_path,
                &cfg.server.gd_webhook_secret,
            )
            .await
        {
            renewed += 1;
        }
    }
    renewed
}
