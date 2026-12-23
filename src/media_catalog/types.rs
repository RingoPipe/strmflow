use crate::integrations::media_meta::TmdbEpisodeGroupBrief;
use crate::models::MediaMigrationGranularity;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodeCellState {
    Present,
    AiredMissing,
    #[default]
    Unaired,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionEpisodeCell {
    pub episode: u32,
    pub state: EpisodeCellState,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub file_size: i64,
    #[serde(default)]
    pub air_date: String,
    #[serde(default)]
    pub ep_title: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VersionProgressRow {
    pub version_key: String,
    pub release_group: String,
    pub quality: String,
    pub language: String,
    pub present_count: usize,
    pub expected_count: usize,
    pub aired_count: usize,
    pub complete: bool,
    pub latest_modified_at: i64,
    pub cells: Vec<VersionEpisodeCell>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonBriefSummary {
    pub season_number: u32,
    pub season_name: String,
    pub folder_id: String,
    pub folder_name: String,
    pub present_episodes: usize,
    pub expected_episodes: u32,
    pub aired_episodes: u32,
    pub season_ended: bool,
    pub version_count: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeasonCatalogDetail {
    pub season_number: u32,
    pub season_name: String,
    pub folder_id: String,
    pub folder_name: String,
    pub expected_episodes: u32,
    pub aired_episodes: u32,
    pub season_ended: bool,
    pub latest_air_date: String,
    pub versions: Vec<VersionProgressRow>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaCatalogCard {
    pub series_key: String,
    pub task_id: String,
    pub drive_id: String,
    pub folder_id: String,
    pub folder_name: String,
    pub rel_path: String,
    pub cloud_path: String,
    pub title: String,
    pub original_title: String,
    pub year: Option<u32>,
    pub media_kind: String,
    pub tmdb_id: Option<i64>,
    pub bangumi_id: Option<i64>,
    pub status: String,
    pub series_ended: bool,
    pub any_season_ended: bool,
    pub grouping_mode: String,
    pub grouping_label: String,
    pub poster_url: String,
    pub has_local_poster: bool,
    pub season_count: usize,
    pub version_count: usize,
    pub present_episodes: usize,
    pub expected_episodes: u32,
    pub aired_episodes: u32,
    pub ready_for_archive: bool,
    pub latest_modified_at: i64,
    pub total_video_files: usize,
    pub seasons_brief: Vec<SeasonBriefSummary>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaCatalogEntryDetail {
    pub card: MediaCatalogCard,
    pub overview: String,
    pub available_episode_groups: Vec<TmdbEpisodeGroupBrief>,
    pub selected_episode_group_id: String,
    pub seasons: Vec<SeasonCatalogDetail>,
    pub has_tmdb_key: bool,
    pub bangumi_enabled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaCatalogListResp {
    pub task_id: String,
    pub task_name: String,
    pub drive_id: String,
    pub has_tmdb_key: bool,
    pub tmdb_source: String,
    pub bangumi_enabled: bool,
    pub items: Vec<MediaCatalogCard>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaSeriesOverrideReq {
    pub task_id: String,
    pub folder_id: String,
    pub tmdb_id: Option<i64>,
    pub bangumi_id: Option<i64>,
    pub grouping_mode: String,
    pub episode_group_id: String,
    pub episode_group_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaCatalogMigrateItemReq {
    pub folder_id: String,
    pub granularity: MediaMigrationGranularity,
    pub season_number: Option<u32>,
    pub season_folder_id: String,
    pub season_folder_name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaCatalogMigrateReq {
    pub src_task_id: String,
    pub dst_task_id: String,
    pub dst_subpath: String,
    pub conflict_policy: String,
    pub refresh_emby: bool,
    pub refresh_rclone: bool,
    pub items: Vec<MediaCatalogMigrateItemReq>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaCatalogMigrateResp {
    pub migrated_items: usize,
    pub moved_meta_files: usize,
    pub regenerated_strms: usize,
    pub skipped_conflicts: usize,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleMatchCandidate {
    pub item_key: String,
    pub folder_id: String,
    pub title: String,
    pub granularity: MediaMigrationGranularity,
    pub season_number: Option<u32>,
    pub season_folder_id: String,
    pub season_folder_name: String,
    pub summary: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuleEvalReport {
    pub rule_id: String,
    pub rule_name: String,
    pub dry_run: bool,
    pub matched_count: usize,
    pub executed_count: usize,
    pub approval_batch_id: Option<String>,
    pub candidates: Vec<RuleMatchCandidate>,
    pub errors: Vec<String>,
}
