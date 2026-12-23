#![warn(clippy::too_many_lines)]

mod bangumi;
mod tmdb;
mod types;

pub use bangumi::{
    fetch_bangumi_cover_bytes, fetch_subject_and_episodes_cached, search_anime_cached,
};
pub use tmdb::{
    fetch_episode_group_detail_cached, fetch_movie_details_cached, fetch_tv_details_cached,
    fetch_tv_episode_groups_cached, fetch_tv_season_cached, is_tmdb_series_ended,
    search_movie_cached, search_tv_cached,
};
pub use types::{
    BangumiEpisodeInfo, BangumiSubjectDetail, TmdbEpisodeGroupBrief, TmdbEpisodeGroupDetail,
    TmdbEpisodeGroupSeason, TmdbEpisodeInfo, TmdbMovieSummary, TmdbSeasonBrief, TmdbTvSummary,
};
