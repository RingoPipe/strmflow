use super::super::channel::{
    try_renew_drive_watch_channel_inner, WatchRenewalAttemptOutcome, WatchRenewalMode,
    WatchRenewalOutcome, WatchWebhookConfig,
};
use super::super::WATCH_RECONCILE_CONCURRENCY;
use super::WatchReconcileReport;
use crate::engine::SyncCoordinator;
use crate::models::DriveRecord;
use anyhow::Result;
use futures::stream::{self, StreamExt};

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

pub(super) async fn reregister_active_watch_channels(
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
