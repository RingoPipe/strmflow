use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaMigrationGranularity {
    #[default]
    Series,
    Season,
    Version,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SharedMetaSyncMode {
    #[default]
    Copy,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaMigrationCompletionScope {
    #[default]
    SeasonEnded,
    SeriesEnded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaMigrationVersionPolicy {
    #[default]
    AllVersions,
    PreferredGroups,
    AnyVersionQuietDays,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaMigrationExecutionMode {
    #[default]
    Approval,
    Auto,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaMigrationConnectorClusterPolicy {
    #[default]
    FallbackApproval,
    AutoMerge,
    MigrateAsIs,
    Strict,
}

fn default_quiet_days() -> u32 {
    7
}

fn default_conflict_policy() -> String {
    "skip_existing".to_string()
}

fn default_rule_cron() -> String {
    "0 4 * * *".to_string()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaMigrationRule {
    pub id: String,
    pub name: String,
    #[serde(default = "crate::models::default_true")]
    pub enabled: bool,
    pub src_task_id: String,
    pub dst_task_id: String,
    #[serde(default)]
    pub dst_subpath: String,
    #[serde(default)]
    pub granularity: MediaMigrationGranularity,
    #[serde(default)]
    pub completion_scope: MediaMigrationCompletionScope,
    #[serde(default)]
    pub version_policy: MediaMigrationVersionPolicy,
    #[serde(default)]
    pub preferred_groups: Vec<String>,
    #[serde(default = "default_quiet_days")]
    pub quiet_days: u32,
    #[serde(default = "default_conflict_policy")]
    pub conflict_policy: String,
    #[serde(default)]
    pub shared_meta_mode: SharedMetaSyncMode,
    #[serde(default = "crate::models::default_true")]
    pub refresh_emby: bool,
    #[serde(default = "crate::models::default_true")]
    pub refresh_rclone: bool,
    #[serde(default)]
    pub execution_mode: MediaMigrationExecutionMode,
    #[serde(default)]
    pub connector_cluster_policy: MediaMigrationConnectorClusterPolicy,
    #[serde(default = "default_rule_cron")]
    pub cron_expr: String,
    #[serde(default)]
    pub last_run_at: Option<String>,
    #[serde(default)]
    pub last_summary: String,
}

impl Default for MediaMigrationRule {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: true,
            src_task_id: String::new(),
            dst_task_id: String::new(),
            dst_subpath: String::new(),
            granularity: MediaMigrationGranularity::Series,
            completion_scope: MediaMigrationCompletionScope::SeasonEnded,
            version_policy: MediaMigrationVersionPolicy::AllVersions,
            preferred_groups: Vec::new(),
            quiet_days: default_quiet_days(),
            conflict_policy: default_conflict_policy(),
            shared_meta_mode: SharedMetaSyncMode::Copy,
            refresh_emby: true,
            refresh_rclone: true,
            execution_mode: MediaMigrationExecutionMode::Approval,
            connector_cluster_policy: MediaMigrationConnectorClusterPolicy::FallbackApproval,
            cron_expr: default_rule_cron(),
            last_run_at: None,
            last_summary: String::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaMetaCacheRecord {
    pub cache_key: String,
    pub provider: String,
    pub payload_json: String,
    pub fetched_at: i64,
    pub expires_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaSeriesOverrideRecord {
    pub series_key: String,
    pub tmdb_id: Option<i64>,
    pub bangumi_id: Option<i64>,
    pub grouping_mode: String,
    pub episode_group_id: String,
    pub episode_group_name: String,
    pub updated_at: i64,
}

impl Default for MediaSeriesOverrideRecord {
    fn default() -> Self {
        Self {
            series_key: String::new(),
            tmdb_id: None,
            bangumi_id: None,
            grouping_mode: "auto".to_string(),
            episode_group_id: String::new(),
            episode_group_name: String::new(),
            updated_at: 0,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PendingMediaMigrationItem {
    pub item_key: String,
    pub rule_id: String,
    pub rule_name: String,
    pub src_task_id: String,
    pub dst_task_id: String,
    #[serde(default)]
    pub dst_subpath: String,
    pub folder_id: String,
    pub title: String,
    pub granularity: MediaMigrationGranularity,
    #[serde(default)]
    pub season_number: Option<u32>,
    #[serde(default)]
    pub season_folder_id: String,
    #[serde(default)]
    pub season_folder_name: String,
    #[serde(default)]
    pub version_key: String,
    #[serde(default)]
    pub file_ids: Vec<String>,
    #[serde(default)]
    pub merge_target_group: String,
    #[serde(default)]
    pub merge_source_groups: Vec<String>,
    #[serde(default)]
    pub has_connector_cluster: bool,
    #[serde(default)]
    pub summary: String,
    #[serde(default = "default_conflict_policy")]
    pub conflict_policy: String,
    #[serde(default)]
    pub shared_meta_mode: SharedMetaSyncMode,
    #[serde(default = "crate::models::default_true")]
    pub refresh_emby: bool,
    #[serde(default = "crate::models::default_true")]
    pub refresh_rclone: bool,
}
