mod aggregate;
mod client;
mod mapping;
mod types;

#[cfg(test)]
mod tests;

pub(in crate::integrations) use aggregate::{
    fetch_emby_dashboard_snapshot, fetch_emby_dashboard_snapshot_cached,
    peek_cached_emby_title_posters,
};
#[allow(unused_imports)]
pub(super) use mapping::dedup_poster_wall_items;
