mod client;
mod cover;
mod search;
mod seasons;
mod subject;

#[cfg(test)]
mod tests;

pub use client::{build_bangumi_rel_cache_key, build_bangumi_subject_cache_key};
pub use cover::fetch_bangumi_cover_bytes;
pub use search::{
    build_bangumi_search_cache_key, search_anime_cached, search_anime_with_hints_cached,
};
pub(crate) use seasons::count_mapped_seasons_reached;
pub use seasons::map_bangumi_chain_to_seasons;
pub(crate) use subject::MAX_BANGUMI_SEQUEL_HOPS;
pub use subject::{
    fetch_subject_and_episodes_cached, fetch_subject_sequel_id_cached,
    resolve_bangumi_season_subjects_cached,
};
