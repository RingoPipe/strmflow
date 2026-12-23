mod emby_image;
mod remote;
mod response;

pub const MAX_EMBY_POSTER_BYTES: usize = 5 * 1024 * 1024;

pub(in crate::integrations) use emby_image::{
    proxy_emby_image_variant, proxy_emby_poster, proxy_emby_poster_cached,
};
pub(in crate::integrations) use remote::{fetch_cached_image_url, fetch_cached_image_url_unlocked};
