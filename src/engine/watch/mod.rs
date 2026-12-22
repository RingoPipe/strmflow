#![warn(clippy::too_many_lines)]

mod channel;
mod reconcile;
mod renewal;
mod target;
mod throttle;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub const WATCH_RENEW_WINDOW_MS: i64 = 24 * 3600 * 1000;
pub const WATCH_RECONCILE_CONCURRENCY: usize = 4;

pub use channel::WatchRenewalOutcome;
pub(super) use reconcile::WatchReconcileLoopState;
pub use reconcile::{
    reconcile_active_watch_channels, schedule_watch_reconciliation, WatchReconcileReport,
};
pub use renewal::{
    renew_drive_watch_channel, renew_drive_watch_channel_scheduled, renew_expiring_watch_channels,
    should_renew_watch_channel, try_renew_drive_watch_channel,
    try_renew_drive_watch_channel_scheduled,
};
pub use throttle::{clear_watch_renewal_throttle, prune_watch_renewal_throttles};
