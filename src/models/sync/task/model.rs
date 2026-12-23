use super::defaults::{default_max_delete_count, default_max_delete_ratio, default_threads};
use super::enums::{
    CloudLinkType, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy, StrmMode,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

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
