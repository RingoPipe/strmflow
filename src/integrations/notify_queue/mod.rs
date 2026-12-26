#![warn(clippy::too_many_lines)]

mod emby_batch;
mod emby_merge;
mod runtime;
mod worker;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

pub(crate) use emby_batch::{
    enqueue_deferred_emby_media_with_debounce, enqueue_emby_media_with_debounce,
};
#[cfg(test)]
pub(crate) use emby_merge::merge_emby_cards;
pub(crate) use emby_merge::{format_episode_set, resolve_emby_local_roots};
pub use runtime::DeferredEmbyBatchInput;
pub(crate) use runtime::{NotifyRuntime, QueuedNotifyJob};
pub(crate) use worker::enqueue_notify_job;
