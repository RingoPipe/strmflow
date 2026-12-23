mod local;
mod target;
mod tmdb;

use crate::models::MoviePilotConfig;
use std::sync::Arc;
use std::time::Duration;

pub(super) use local::read_local_cover_with_guard;
#[cfg(test)]
pub(super) use local::try_read_local_cover_bytes;
pub(super) use target::resolve_emby_enrichment_target;
pub(crate) use target::select_emby_public_link_for_webhook;
pub(in crate::integrations) use tmdb::fetch_tmdb_cover_bytes;
pub(super) use tmdb::is_safe_tmdb_image_path;

pub(super) const DEFAULT_LOCAL_COVER_TIMEOUT: Duration = Duration::from_secs(2);

pub struct EmbyCoverFetchOptions<'a> {
    pub poster_style: &'a str,
    pub tmdb_api_key: &'a str,
    pub local_roots: &'a [String],
    pub moviepilot: Option<&'a MoviePilotConfig>,
    pub blocking_fs_semaphore: Option<Arc<tokio::sync::Semaphore>>,
    pub local_cover_timeout: Option<Duration>,
}
