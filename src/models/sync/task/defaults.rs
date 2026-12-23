use super::enums::{
    CloudLinkType, MetaConflictPolicy, MetaDownloadSource, MetaLocalOnlyPolicy, StrmMode,
};
use super::model::{SyncTask, TaskFolderMapping};
use crate::models::{
    default_max_meta_size_mb, default_meta_exts, default_strm_exts, default_true,
    default_upload_whitelist,
};

pub const DEFAULT_MAX_DELETE_COUNT: usize = 200;
pub const DEFAULT_MAX_DELETE_RATIO: f64 = 0.15;

pub(super) fn default_max_delete_count() -> usize {
    DEFAULT_MAX_DELETE_COUNT
}

pub(super) fn default_max_delete_ratio() -> f64 {
    DEFAULT_MAX_DELETE_RATIO
}

pub(super) fn default_threads() -> usize {
    0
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
