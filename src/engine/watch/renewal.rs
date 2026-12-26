use super::channel::{
    try_renew_drive_watch_channel_inner, WatchRenewalAttemptOutcome, WatchRenewalMode,
    WatchRenewalOutcome, WatchWebhookConfig,
};
use super::throttle::prune_watch_renewal_throttles;
use super::WATCH_RENEW_WINDOW_MS;
use crate::engine::SyncCoordinator;
use crate::models::DriveRecord;
use anyhow::Result;

pub fn should_renew_watch_channel(drive: &DriveRecord, now_epoch_ms: i64) -> bool {
    !drive.watch_channel_id.is_empty()
        && drive
            .watch_expiration
            .is_some_and(|exp_ms| exp_ms.saturating_sub(now_epoch_ms) < WATCH_RENEW_WINDOW_MS)
}

/// Attempts a direct, unthrottled renewal of a single drive's Google Drive Watch channel if it is
/// within the 24-hour renewal window, returning a structured `Result<WatchRenewalOutcome>` while
/// logging all failure causes and updating `strmflow_watch_renewals_total`.
pub async fn try_renew_drive_watch_channel(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> Result<WatchRenewalOutcome> {
    let webhook = WatchWebhookConfig {
        public_url,
        gd_webhook_path,
        gd_webhook_secret,
    };
    try_renew_drive_watch_channel_inner(coord, drive_id, webhook, WatchRenewalMode::DirectExpiring)
        .await
        .map(WatchRenewalAttemptOutcome::into_outcome)
}

/// Attempts a scheduled renewal of a single drive's Google Drive Watch channel with per-drive
/// exponential backoff on transient faults and bounded suppression on terminal faults.
pub async fn try_renew_drive_watch_channel_scheduled(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> Result<WatchRenewalOutcome> {
    let webhook = WatchWebhookConfig {
        public_url,
        gd_webhook_path,
        gd_webhook_secret,
    };
    try_renew_drive_watch_channel_inner(
        coord,
        drive_id,
        webhook,
        WatchRenewalMode::ScheduledExpiring,
    )
    .await
    .map(WatchRenewalAttemptOutcome::into_outcome)
}

/// Renews a single drive's Google Drive Watch channel directly (without scheduled backoff) if it
/// is within the 24-hour renewal window. Registers and persists the replacement channel BEFORE
/// stopping the old one so transient network/API errors never leave the drive without an active
/// Push channel. Returns `true` if the channel was renewed, `false` if skipped or failed.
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

/// Renews a single drive's Google Drive Watch channel for scheduled background ticks, applying
/// per-drive backoff and bounded terminal fault suppression.
pub async fn renew_drive_watch_channel_scheduled(
    coord: &SyncCoordinator,
    drive_id: &str,
    public_url: &str,
    gd_webhook_path: &str,
    gd_webhook_secret: &str,
) -> bool {
    matches!(
        try_renew_drive_watch_channel_scheduled(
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
    if coord.is_shutting_down() {
        return 0;
    }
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
    let public_url = cfg.server.public_url.trim();
    if !public_url.starts_with("https://") {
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
    let active_watch_ids: std::collections::HashSet<String> = drives
        .iter()
        .filter(|d| !d.watch_channel_id.is_empty())
        .map(|d| d.drive_id.clone())
        .collect();
    prune_watch_renewal_throttles(coord, active_watch_ids.iter().map(String::as_str));
    coord.prune_watch_failures(&active_watch_ids);
    let now_epoch_ms = chrono::Utc::now().timestamp_millis();
    let mut renewed = 0usize;
    for d in drives {
        if coord.is_shutting_down() {
            break;
        }
        if should_renew_watch_channel(&d, now_epoch_ms)
            && renew_drive_watch_channel_scheduled(
                coord,
                &d.drive_id,
                public_url,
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
