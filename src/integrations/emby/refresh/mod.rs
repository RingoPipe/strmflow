mod jobs;
mod manual;
mod notify;
mod single_server;

pub(super) const MAX_CONCURRENT_EMBY_ITEM_REFRESHES: usize = 4;

pub(in crate::integrations) use manual::{
    manual_force_refresh_emby, manual_force_refresh_emby_report,
    manual_force_refresh_emby_with_options,
};
pub use manual::{
    EmbyForceRefreshEntry, EmbyForceRefreshReport, EmbyManualRefreshMode, EmbyManualRefreshOptions,
};
pub(in crate::integrations) use notify::{notify_emby_changes, notify_emby_changes_preoptimized};
#[cfg(test)]
pub(super) use single_server::force_refresh_single_server;
