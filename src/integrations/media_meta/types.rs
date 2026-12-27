use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TmdbSeasonBrief {
    pub season_number: u32,
    pub name: String,
    pub episode_count: u32,
    pub air_date: String,
    pub poster_path: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TmdbTvSummary {
    pub id: i64,
    pub name: String,
    pub original_name: String,
    pub status: String,
    pub first_air_date: String,
    pub overview: String,
    pub poster_path: String,
    pub backdrop_path: String,
    pub number_of_seasons: u32,
    pub number_of_episodes: u32,
    pub seasons: Vec<TmdbSeasonBrief>,
    pub genre_ids: Vec<u32>,
    pub origin_countries: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TmdbMovieSummary {
    pub id: i64,
    pub title: String,
    pub original_title: String,
    pub status: String,
    pub release_date: String,
    pub overview: String,
    pub poster_path: String,
    pub backdrop_path: String,
    pub genre_ids: Vec<u32>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TmdbEpisodeInfo {
    pub episode_number: u32,
    pub name: String,
    pub air_date: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TmdbEpisodeGroupBrief {
    pub id: String,
    pub name: String,
    pub group_type: u32,
    pub group_count: u32,
    pub episode_count: u32,
    pub description: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TmdbEpisodeGroupSeason {
    pub order: u32,
    pub name: String,
    pub episodes: Vec<TmdbEpisodeInfo>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TmdbEpisodeGroupDetail {
    pub id: String,
    pub name: String,
    pub group_type: u32,
    pub groups: Vec<TmdbEpisodeGroupSeason>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BangumiEpisodeInfo {
    pub sort: u32,
    pub ep: u32,
    pub name: String,
    pub airdate: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BangumiSubjectDetail {
    pub id: i64,
    pub name: String,
    pub name_cn: String,
    pub platform: String,
    pub date: String,
    pub poster_url: String,
    pub total_episodes: u32,
    pub episodes: Vec<BangumiEpisodeInfo>,
}
