mod client;
mod cover;
mod search;
mod subject;

#[cfg(test)]
mod tests;

pub use cover::fetch_bangumi_cover_bytes;
pub use search::{
    build_bangumi_search_cache_key, search_anime_cached, search_anime_with_hints_cached,
};
pub use subject::{
    fetch_subject_and_episodes_cached, fetch_subject_sequel_id_cached,
    resolve_bangumi_season_subjects_cached,
};
