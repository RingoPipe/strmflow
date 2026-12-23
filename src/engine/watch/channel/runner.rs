use super::super::target::{
    load_watch_renewal_target, prepare_watch_renewal_target, PreparedWatchRenewal,
};
use super::super::throttle::is_pre_db_throttled;
use super::commit::commit_renewed_watch_channel;
use super::register::register_replacement_watch_channel;
use super::types::{WatchRenewalAttemptOutcome, WatchRenewalMode, WatchWebhookConfig};
use crate::engine::SyncCoordinator;
use anyhow::Result;
use std::time::Instant;

pub(in crate::engine::watch) async fn try_renew_drive_watch_channel_inner(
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
