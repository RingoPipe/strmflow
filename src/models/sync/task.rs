use crate::models::{
    default_max_meta_size_mb, default_meta_exts, default_strm_exts, default_true,
    default_upload_whitelist,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StrmMode {
    Local,
    #[default]
    Cloud,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloudLinkType {
    Alist,
    FastembyRedia,
    Custom,
    #[default]
    Cd2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaDownloadSource {
    LocalMount,
    #[default]
    DriveApi,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaConflictPolicy {
    CloudOverwrite,
    LocalUpload,
    NewerWins,
    #[default]
    KeepLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MetaLocalOnlyPolicy {
    DeleteLocal,
    KeepUnlessCloudDeleted,
    UploadToCloud,
    #[default]
    KeepLocal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SyncTriggerMode {
    FullTree,
    FullLocal,
    IncrementalApi,
    RealtimeWebhook,
}

pub const DEFAULT_MAX_DELETE_COUNT: usize = 200;
pub const DEFAULT_MAX_DELETE_RATIO: f64 = 0.15;

fn default_max_delete_count() -> usize {
    DEFAULT_MAX_DELETE_COUNT
}

fn default_max_delete_ratio() -> f64 {
    DEFAULT_MAX_DELETE_RATIO
}

fn default_threads() -> usize {
    0
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TaskFolderMapping {
    pub cloud_path: String,
    pub cloud_folder_id: String,
    pub strm_sub_dir: String,
    pub local_mount_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncTask {
    pub id: String,
    pub name: String,
    #[serde(default = "crate::models::default_true")]
    pub enabled: bool,

    pub drive_id: String,
    pub cloud_monitor_path: String,
    pub cloud_monitor_folder_id: String,
    #[serde(default)]
    pub local_mount_root: String,
    pub strm_output_dir: String,
    #[serde(default)]
    pub folder_mappings: Vec<TaskFolderMapping>,
    #[serde(default)]
    pub mount_check_group_id: String,

    #[serde(default)]
    pub realtime_webhook_enabled: bool,
    #[serde(default)]
    pub poll_interval_seconds: u64,
    #[serde(default)]
    pub full_sync_interval_hours: u64,
    #[serde(default = "default_threads")]
    pub num_threads: usize, // Metadata download streams (0 = auto-adaptive by carrier, >0 = manual streams)
    #[serde(default)]
    pub meta_download_cap: usize, // 0 = follow carrier recommended cap; >0 = custom cap override
    #[serde(default)]
    pub meta_upload_streams: usize, // Metadata upload streams (0 = auto-adaptive by writable carrier, >0 = manual streams)
    #[serde(default)]
    pub meta_upload_cap: usize, // 0 = follow writable carrier recommended cap; >0 = custom cap override

    pub strm_mode: StrmMode,
    pub cloud_link_type: CloudLinkType,
    #[serde(default)]
    pub cloud_base_url: String,
    #[serde(default)]
    pub cloud_url_suffix: String,
    #[serde(default)]
    pub strm_strip_prefix: String,
    #[serde(default = "crate::models::default_strm_exts")]
    pub strm_exts: String,
    #[serde(default)]
    pub min_video_size_mb: u64,
    #[serde(default)]
    pub exclude_keywords: String,
    #[serde(default = "crate::models::default_true")]
    pub skip_bdmv_fragments: bool,
    #[serde(default)]
    pub force_overwrite_strm: bool,

    #[serde(default = "crate::models::default_true")]
    pub download_missing_meta: bool,
    pub meta_download_source: MetaDownloadSource,
    #[serde(default = "crate::models::default_meta_exts")]
    pub meta_exts: String,
    /// Per-file metadata download size limit in MB (`0` = unlimited).
    #[serde(default = "crate::models::default_max_meta_size_mb")]
    pub max_meta_size_mb: u64,
    /// When true, oversized metadata files are queued into pending approvals for manual
    /// selective download or dismissal; when false, they are silently ignored.
    #[serde(default = "crate::models::default_true")]
    pub oversized_meta_approval_enabled: bool,
    pub conflict_policy: MetaConflictPolicy,
    pub local_only_policy: MetaLocalOnlyPolicy,
    #[serde(default = "crate::models::default_upload_whitelist")]
    pub upload_meta_whitelist: String,

    #[serde(default = "crate::models::default_true")]
    pub enable_paired_orphan_gc: bool,
    #[serde(default)]
    pub protect_subtitles_on_delete: bool,
    #[serde(default = "crate::models::default_true")]
    pub clean_empty_folders: bool,
    #[serde(default = "crate::models::default_true")]
    pub direct_folder_delete_fastpath: bool,

    #[serde(default = "crate::models::default_true")]
    pub circuit_breaker_enabled: bool,
    #[serde(default = "default_max_delete_count")]
    pub max_delete_count: usize,
    #[serde(default = "default_max_delete_ratio")]
    pub max_delete_ratio: f64,

    pub last_run_at: Option<DateTime<Utc>>,
    pub last_status: String,
}

impl Default for SyncTask {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            enabled: default_true(),
            drive_id: String::new(),
            cloud_monitor_path: String::new(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: String::new(),
            strm_output_dir: String::new(),
            folder_mappings: Vec::new(),
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: default_threads(),
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::default(),
            cloud_link_type: CloudLinkType::default(),
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: default_strm_exts(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: default_true(),
            force_overwrite_strm: false,
            download_missing_meta: default_true(),
            meta_download_source: MetaDownloadSource::default(),
            meta_exts: default_meta_exts(),
            max_meta_size_mb: default_max_meta_size_mb(),
            oversized_meta_approval_enabled: default_true(),
            conflict_policy: MetaConflictPolicy::default(),
            local_only_policy: MetaLocalOnlyPolicy::default(),
            upload_meta_whitelist: default_upload_whitelist(),
            enable_paired_orphan_gc: default_true(),
            protect_subtitles_on_delete: false,
            clean_empty_folders: default_true(),
            direct_folder_delete_fastpath: default_true(),
            circuit_breaker_enabled: default_true(),
            max_delete_count: default_max_delete_count(),
            max_delete_ratio: default_max_delete_ratio(),
            last_run_at: None,
            last_status: String::new(),
        }
    }
}

impl SyncTask {
    /// Returns explicit multi-folder mappings if configured, or falls back to the single-folder fields.
    pub fn effective_mappings(&self) -> Vec<TaskFolderMapping> {
        let valid: Vec<TaskFolderMapping> = self
            .folder_mappings
            .iter()
            .filter(|m| !m.cloud_path.trim().is_empty() || !m.local_mount_path.trim().is_empty())
            .cloned()
            .collect();
        if !valid.is_empty() {
            return valid;
        }
        vec![TaskFolderMapping {
            cloud_path: if self.cloud_monitor_path.trim().is_empty() {
                "/".to_string()
            } else {
                self.cloud_monitor_path.clone()
            },
            cloud_folder_id: self.cloud_monitor_folder_id.clone(),
            strm_sub_dir: String::new(),
            local_mount_path: self.local_mount_root.clone(),
        }]
    }
}
