mod delivery;
mod dispatch;
mod payload;

#[cfg(test)]
pub(super) use delivery::MAX_CONCURRENT_WEBHOOK_BATCHES_PER_TARGET;
pub(super) use dispatch::{notify_outbound_webhooks, notify_outbound_webhooks_preoptimized};
pub(super) use payload::build_clouddrive2_compat_payload;
#[cfg(test)]
pub(super) use payload::filter_webhook_events;
pub use payload::CLOUDDRIVE2_WEBHOOK_CHUNK_SIZE;
