use super::super::parser::ParsedEpisodeFile;
use crate::models::CloudNode;
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub(in crate::media_catalog) struct ScannedSeasonBucket {
    pub season_number: u32,
    pub folder_id: String,
    pub folder_name: String,
    pub versions: BTreeMap<String, ScannedVersionBucket>,
}

#[derive(Debug, Clone, Default)]
pub(in crate::media_catalog) struct ScannedVersionBucket {
    pub release_group: String,
    pub quality: String,
    pub language: String,
    pub latest_modified_at: i64,
    pub episodes: BTreeMap<u32, ParsedEpisodeFile>,
}

#[derive(Debug, Clone)]
pub(in crate::media_catalog) struct ScannedMediaEntry {
    pub series_key: String,
    pub task_id: String,
    pub drive_id: String,
    pub folder_id: String,
    pub folder_name: String,
    pub rel_path: String,
    pub cloud_path: String,
    pub has_local_poster: bool,
    pub title: String,
    pub original_title: String,
    pub year: Option<u32>,
    pub tmdb_id: Option<i64>,
    pub nfo_status: String,
    pub nfo_plot: String,
    pub nfo_genres: Vec<String>,
    pub is_movie: bool,
    pub total_video_files: usize,
    pub latest_modified_at: i64,
    pub seasons: BTreeMap<u32, ScannedSeasonBucket>,
    pub movie_versions: Vec<ParsedEpisodeFile>,
}

pub(super) type RawScannedEntry = (CloudNode, Vec<CloudNode>, Vec<(CloudNode, String)>);
