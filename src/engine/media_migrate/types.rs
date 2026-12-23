use crate::models::{DownstreamChangeEvent, DriveRecord, SyncTask, TaskFolderMapping};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::PathBuf;

pub const MOVE_STASH_DIR_NAME: &str = ".strmflow_migrate_stash";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalMoveConflictPolicy {
    #[default]
    SkipExisting,
    KeepNewer,
    Overwrite,
}

impl LocalMoveConflictPolicy {
    pub fn from_str_lossy(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "keep_newer" => Self::KeepNewer,
            "overwrite" => Self::Overwrite,
            _ => Self::SkipExisting,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NonTaskStrmMode {
    #[default]
    RegenerateByTask,
    MetaOnly,
    RewritePrefix,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FmMoveMigrationOpts {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub conflict_policy: LocalMoveConflictPolicy,
    #[serde(default)]
    pub strm_mode: NonTaskStrmMode,
    #[serde(default)]
    pub custom_src_local_dir: String,
    #[serde(default)]
    pub custom_dst_local_dir: String,
    #[serde(default)]
    pub strm_rewrite_from_prefix: String,
    #[serde(default)]
    pub strm_rewrite_to_prefix: String,
    #[serde(default = "crate::models::default_true")]
    pub refresh_emby: bool,
    #[serde(default = "crate::models::default_true")]
    pub refresh_rclone: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmMoveInspectReq {
    #[serde(default)]
    pub src_drive_id: String,
    #[serde(default)]
    pub item_ids: Vec<String>,
    #[serde(default)]
    pub dst_drive_id: String,
    #[serde(default)]
    pub dst_folder_id: String,
    #[serde(default)]
    pub dst_path: String,
    #[serde(default)]
    pub custom_src_local_dir: String,
    #[serde(default)]
    pub custom_dst_local_dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmMoveTaskMatch {
    pub task_id: String,
    pub task_name: String,
    pub drive_id: String,
    pub strm_root: String,
    pub mapping_cloud_path: String,
    pub local_target_path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmMoveInspectResp {
    pub same_drive: bool,
    pub src_task: Option<FmMoveTaskMatch>,
    pub dst_task: Option<FmMoveTaskMatch>,
    pub src_local_path: String,
    pub dst_local_path: String,
    pub local_strm_count: usize,
    pub local_meta_count: usize,
    pub target_conflict_count: usize,
    pub default_enabled: bool,
    pub suggested_strm_mode: NonTaskStrmMode,
    pub reason: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FmMoveMigrationSummary {
    pub enabled: bool,
    pub moved_meta_files: usize,
    pub regenerated_strms: usize,
    pub rewritten_strms: usize,
    pub skipped_conflicts: usize,
    pub stashed_items: usize,
    pub reclaimed_items: usize,
    pub emby_notified: bool,
    #[serde(default)]
    pub messages: Vec<String>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ResolvedTaskBinding {
    pub task: SyncTask,
    pub mapping: TaskFolderMapping,
    pub drive: DriveRecord,
    pub monitor_prefix: String,
    pub mapping_strm_root: PathBuf,
    pub rel_path: String,
    pub local_path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct CloudMovedItem {
    pub file_id: String,
    pub item_name: String,
    pub is_dir: bool,
    pub src_cloud_path: String,
    pub dst_cloud_path: String,
}

#[derive(Debug, Clone, Default)]
pub struct MigratedChangeSet {
    pub skip_delete_file_ids: HashSet<String>,
    pub skip_delete_rel_paths: HashSet<String>,
    pub emby_events: Vec<DownstreamChangeEvent>,
    pub protected_roots: Vec<String>,
    pub migrated_count: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StashFingerprintEntry {
    pub file_id: String,
    pub rel_path: String,
    pub md5_checksum: String,
    pub size: i64,
}
