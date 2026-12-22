mod cache;
mod formatting;
mod poster_proxy;
mod snapshot;

#[cfg(test)]
mod tests;

pub(super) use cache::{
    get_poster_fetch_lock, DashboardSnapshotCache, EmbyPosterCache,
    MAX_CONCURRENT_REMOTE_COVER_FETCHES,
};
pub(super) use formatting::{
    is_valid_poster_tag, normalize_media_title_key, parse_virtual_folders,
    validate_poster_content_type,
};
pub use poster_proxy::MAX_EMBY_POSTER_BYTES;
pub(super) use poster_proxy::{
    fetch_cached_image_url, fetch_cached_image_url_unlocked, proxy_emby_image_variant,
    proxy_emby_poster, proxy_emby_poster_cached,
};
pub(super) use snapshot::{
    fetch_emby_dashboard_snapshot, fetch_emby_dashboard_snapshot_cached,
    peek_cached_emby_title_posters,
};
