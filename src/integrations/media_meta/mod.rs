#![warn(clippy::too_many_lines)]

mod bangumi;
mod tmdb;
mod types;

pub use bangumi::{
    build_bangumi_rel_cache_key, build_bangumi_search_cache_key, build_bangumi_subject_cache_key,
    fetch_bangumi_cover_bytes, fetch_subject_and_episodes_cached, fetch_subject_sequel_id_cached,
    map_bangumi_chain_to_seasons, resolve_bangumi_season_subjects_cached, search_anime_cached,
    search_anime_with_hints_cached,
};
pub(crate) use bangumi::{count_mapped_seasons_reached, MAX_BANGUMI_SEQUEL_HOPS};
pub use tmdb::{
    build_tmdb_fail_sentinel_key, fetch_episode_group_detail_cached, fetch_movie_details_cached,
    fetch_tv_details_cached, fetch_tv_episode_groups_cached, fetch_tv_season_cached,
    is_tmdb_series_ended, search_movie_cached, search_tv_cached,
};
pub use types::{
    BangumiEpisodeInfo, BangumiSubjectDetail, TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail,
    TmdbEpisodeGroupSeason, TmdbEpisodeInfo, TmdbMovieSummary, TmdbSeasonBrief, TmdbTvSummary,
};
