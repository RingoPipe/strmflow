use super::SyncCoordinator;
use crate::models::*;

pub const WATCH_RENEW_WINDOW_MS: i64 = 24 * 3600 * 1000;

pub fn should_renew_watch_channel(drive: &DriveRecord, now_epoch_ms: i64) -> bool {
    !drive.watch_channel_id.is_empty()
        && drive
            .watch_expiration
            .is_some_and(|exp_ms| exp_ms.saturating_sub(now_epoch_ms) < WATCH_RENEW_WINDOW_MS)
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
    // Reload fresh drive state right before renewing so we use the latest
    // start_page_token and abort if the watch channel was stopped or
    // already renewed by an API call.
    let drive_id_owned = drive_id.to_string();
    let Ok(Some((fresh_drive, acc))) = coord
        .db
        .run_blocking(move |db| {
            let Some(fresh_drive) = db.get_drive(&drive_id_owned)? else {
                return Ok(None);
            };
            let watch_acc_id = fresh_drive.effective_watch_account_id().to_string();
            let Some(acc) = db.get_account(&watch_acc_id)? else {
                return Ok(None);
            };
            Ok(Some((fresh_drive, acc)))
        })
        .await
    else {
        return false;
    };
    let fresh_now_ms = chrono::Utc::now().timestamp() * 1000;
    if !should_renew_watch_channel(&fresh_drive, fresh_now_ms) {
        return false;
    }
    let old_channel_id = fresh_drive.watch_channel_id.clone();
    let old_resource_id = fresh_drive.watch_resource_id.clone();
    let cb = format!(
        "{}/{}",
        public_url.trim_end_matches('/'),
        gd_webhook_path.trim_start_matches('/')
    );
    // Register and persist the replacement channel BEFORE stopping the old one
    // so transient network/API errors never leave the drive without an active Push channel.
    if let Ok(reg) = coord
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
        if let Err(e) = coord
            .db
            .update_drive_watch_channel(
                &fresh_drive.drive_id,
                &reg.channel_id,
                &reg.resource_id,
                Some(reg.expiration_ms),
            )
            .await
        {
            tracing::warn!(
                "Failed to persist renewed watch channel for drive {}: {}",
                fresh_drive.drive_id,
                e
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
                }
            }
            return false;
        }
        if !old_channel_id.is_empty()
            && !old_resource_id.is_empty()
            && old_channel_id != reg.channel_id
        {
            let _ = coord
                .gdrive
                .stop_watch_channel(&acc, &old_channel_id, &old_resource_id)
                .await;
        }
        coord.emit_log(
            "SUCCESS",
            "WatchRenew",
            format!("网盘 '{}' Webhook 通道已自动续期", fresh_drive.drive_name),
        );
        return true;
    }
    false
}

/// Runs a single synchronous pass over all drives to renew any watch channel within 24h of expiry.
/// Returns the number of channels renewed.
pub async fn renew_expiring_watch_channels(coord: &SyncCoordinator) -> usize {
    let Ok(cfg) = coord.db.load_config() else {
        return 0;
    };
    if !cfg.server.public_url.starts_with("https://") {
        return 0;
    }
    let Ok(drives) = coord.db.list_drives().await else {
        return 0;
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
