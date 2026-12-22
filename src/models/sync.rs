use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

fn default_pull_concurrency_mode() -> String {
    "auto".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveRecord {
    pub drive_id: String,
    pub account_id: String,
    #[serde(default)]
    pub watch_account_id: String, // Optional dedicated account (e.g. non-expiring SA) for Push Watch & incremental sync; empty = fallback to account_id
    #[serde(default)]
    pub pool_id: String,
    #[serde(default = "default_pull_concurrency_mode")]
    pub pull_concurrency_mode: String, // "auto" | "manual"
    #[serde(default)]
    pub pull_concurrency: usize, // auto: 0 = uncalibrated, >0 = calibrated locked; manual: >=1 user stream count
    #[serde(default)]
    pub pull_stream_cap: usize, // 0 = use empirically recommended cap by carrier size & projects; >0 = user cap override
    #[serde(default)]
    pub pull_calibrated_at: Option<DateTime<Utc>>,
    pub drive_name: String,
    #[serde(default)]
    pub remark: String,
    pub is_team_drive: bool,
    pub start_page_token: String,
    pub watch_channel_id: String,
    pub watch_resource_id: String,
    pub watch_expiration: Option<i64>,
    pub total_nodes: i64,
    pub last_full_sync_at: Option<DateTime<Utc>>,
    pub last_inc_sync_at: Option<DateTime<Utc>>,
}

impl DriveRecord {
    /// Returns the dedicated Watch/incremental account ID if configured, otherwise falls back to `account_id`.
    pub fn effective_watch_account_id(&self) -> &str {
        let w = self.watch_account_id.trim();
        if !w.is_empty() {
            w
        } else {
            self.account_id.as_str()
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CloudNode {
    pub id: String,
    pub drive_id: String,
    pub parent_id: String,
    pub name: String,
    pub mime_type: String,
    pub is_dir: bool,
    pub size: i64,
    pub md5_checksum: String,
    pub modified_time: i64,
    pub shortcut_target_id: String,
    pub shortcut_target_mime: String,
    pub trashed: bool,
}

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
    #[serde(default = "super::default_true")]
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
    #[serde(default = "super::default_strm_exts")]
    pub strm_exts: String,
    #[serde(default)]
    pub min_video_size_mb: u64,
    #[serde(default)]
    pub exclude_keywords: String,
    #[serde(default = "super::default_true")]
    pub skip_bdmv_fragments: bool,
    #[serde(default)]
    pub force_overwrite_strm: bool,

    #[serde(default = "super::default_true")]
    pub download_missing_meta: bool,
    pub meta_download_source: MetaDownloadSource,
    #[serde(default = "super::default_meta_exts")]
    pub meta_exts: String,
    /// Per-file metadata download size limit in MB (`0` = unlimited).
    #[serde(default = "super::default_max_meta_size_mb")]
    pub max_meta_size_mb: u64,
    /// When true, oversized metadata files are queued into pending approvals for manual
    /// selective download or dismissal; when false, they are silently ignored.
    #[serde(default = "super::default_true")]
    pub oversized_meta_approval_enabled: bool,
    pub conflict_policy: MetaConflictPolicy,
    pub local_only_policy: MetaLocalOnlyPolicy,
    #[serde(default = "super::default_upload_whitelist")]
    pub upload_meta_whitelist: String,

    #[serde(default = "super::default_true")]
    pub enable_paired_orphan_gc: bool,
    #[serde(default)]
    pub protect_subtitles_on_delete: bool,
    #[serde(default = "super::default_true")]
    pub clean_empty_folders: bool,
    #[serde(default = "super::default_true")]
    pub direct_folder_delete_fastpath: bool,

    #[serde(default = "super::default_true")]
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
            enabled: super::default_true(),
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
            strm_exts: super::default_strm_exts(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: super::default_true(),
            force_overwrite_strm: false,
            download_missing_meta: super::default_true(),
            meta_download_source: MetaDownloadSource::default(),
            meta_exts: super::default_meta_exts(),
            max_meta_size_mb: super::default_max_meta_size_mb(),
            oversized_meta_approval_enabled: super::default_true(),
            conflict_policy: MetaConflictPolicy::default(),
            local_only_policy: MetaLocalOnlyPolicy::default(),
            upload_meta_whitelist: super::default_upload_whitelist(),
            enable_paired_orphan_gc: super::default_true(),
            protect_subtitles_on_delete: false,
            clean_empty_folders: super::default_true(),
            direct_folder_delete_fastpath: super::default_true(),
            circuit_breaker_enabled: super::default_true(),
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DuplicateStrmPolicy {
    #[default]
    Skip,
    ForceGenerate,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DuplicateStrmConflict {
    pub rel_path: String,
    /// "duplicate_dir" | "duplicate_file"
    pub conflict_kind: String,
    pub conflict_target: String,
    pub duplicate_count: usize,
    pub skipped: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct OversizedMetaSummary {
    pub rel_path: String,
    pub file_size: i64,
    pub limit_mb: u64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SyncExecutionStats {
    pub task_id: String,
    pub task_name: String,
    pub mode: String,
    pub dry_run: bool,
    pub duration_ms: u128,
    pub strm_created: usize,
    pub strm_updated: usize,
    pub strm_deleted: usize,
    pub folders_fast_deleted: usize,
    pub meta_downloaded: usize,
    pub meta_uploaded: usize,
    pub meta_deleted_or_gc: usize,
    #[serde(default)]
    pub meta_oversize_skipped: usize,
    pub duplicate_siblings_spared: usize,
    pub wash_upgrades_refreshed: usize,
    pub circuit_breaker_triggered: bool,
    pub pending_approval_id: Option<String>,
    #[serde(default)]
    pub duplicate_conflicts_skipped: usize,
    #[serde(default)]
    pub duplicate_conflicts: Vec<DuplicateStrmConflict>,
    #[serde(default)]
    pub oversized_meta_items: Vec<OversizedMetaSummary>,
    #[serde(default)]
    pub sample_actions: Vec<String>,
    #[serde(default)]
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownstreamChangeEvent {
    pub action: String,
    pub media_kind: String,
    pub is_dir: bool,
    pub cloud_rel_path: String,
    pub local_path: String,
    pub file_size: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalBatchKind {
    OversizedMeta,
    #[default]
    DeleteCircuitBreaker,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct PendingOversizedMetaItem {
    pub item_key: String,
    #[serde(default)]
    pub drive_id: String,
    #[serde(default)]
    pub file_id: String,
    pub rel_path: String,
    #[serde(default)]
    pub full_cloud_path: String,
    pub dst_path: String,
    #[serde(default)]
    pub local_mount_root: String,
    #[serde(default)]
    pub use_local_mount: bool,
    pub file_size: i64,
    pub limit_mb: u64,
}

pub fn format_oversized_meta_reason(count: usize, total_bytes: i64, limit_mb: u64) -> String {
    let mb = total_bytes.max(0) as f64 / (1024.0 * 1024.0);
    let size_label = if mb >= 1024.0 {
        format!("{:.2} GB", mb / 1024.0)
    } else {
        format!("{:.1} MB", mb)
    };
    format!(
        "发现 {} 个超过 {} MB 上限的元数据文件（合计 {}），已跳过下载，可按需勾选拉取或忽略",
        count, limit_mb, size_label
    )
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CircuitBreakerMeta {
    /// "count" | "ratio" | "wipeout"
    #[serde(default)]
    pub rule: String,
    /// Optional origin tag such as "emby_webhook"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default)]
    pub current_net_deletes: usize,
    #[serde(default)]
    pub recent_net_deletes: usize,
    #[serde(default)]
    pub window_minutes: u16,
    #[serde(default)]
    pub threshold_count: usize,
    #[serde(default)]
    pub threshold_ratio: f64,
    #[serde(default)]
    pub total_existing_strms: usize,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PendingApprovalBatch {
    pub id: String,
    #[serde(default)]
    pub kind: ApprovalBatchKind,
    pub task_id: String,
    pub task_name: String,
    pub created_at: DateTime<Utc>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub breaker_meta: Option<CircuitBreakerMeta>,
    #[serde(default)]
    pub delete_strm_paths: Vec<String>,
    #[serde(default)]
    pub delete_folder_paths: Vec<String>,
    #[serde(default)]
    pub delete_meta_paths: Vec<String>,
    #[serde(default)]
    pub oversized_meta_items: Vec<PendingOversizedMetaItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateNodeBrief {
    pub id: String,
    pub size: i64,
    pub md5_checksum: String,
    pub modified_time: i64,
    pub mime_type: String,
    pub child_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateSiblingGroup {
    pub drive_id: String,
    pub parent_id: String,
    pub parent_path: String,
    pub name: String,
    pub is_dir: bool,
    pub count: usize,
    pub node_ids: Vec<String>,
    /// "dir_duplicate" | "file_identical" | "file_size_mismatch" | "file_has_zero_byte"
    #[serde(default)]
    pub conflict_kind: String,
    #[serde(default)]
    pub nodes: Vec<DuplicateNodeBrief>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DriveDuplicatesSummary {
    pub groups: Vec<DuplicateSiblingGroup>,
    pub total_duplicate_groups: usize,
    pub duplicate_dir_groups: usize,
    pub duplicate_file_identical_groups: usize,
    pub duplicate_file_mismatch_groups: usize,
    pub duplicate_file_zero_groups: usize,
    pub standalone_zero_byte_files: usize,
    pub empty_dirs: usize,
    pub account_read_only: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeMismatchPolicy {
    #[default]
    KeepLargest,
    KeepNewestValid,
    SmartByType,
    RenameKeepAll,
    Skip,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DriveDedupeOptions {
    #[serde(default = "super::default_true")]
    pub dry_run: bool,
    #[serde(default)]
    pub path_prefix: String,
    #[serde(default = "super::default_true")]
    pub merge_duplicate_dirs: bool,
    #[serde(default = "super::default_true")]
    pub dedupe_identical_files: bool,
    #[serde(default)]
    pub size_mismatch_policy: SizeMismatchPolicy,
    #[serde(default = "super::default_true")]
    pub clean_zero_byte_files: bool,
    #[serde(default = "super::default_true")]
    pub clean_empty_dirs: bool,
    /// Optional explicit pool ID for writable accounts; empty = auto-use drive's pool writable accounts or primary account.
    #[serde(default)]
    pub write_pool_id: String,
    /// Write streams for file-level dedupe/trash/rename (0 = auto-adaptive by writable carrier, >0 = manual streams).
    #[serde(default)]
    pub concurrency: usize,
    /// Allow exceeding the empirically recommended write stream cap (e.g. >6 single / >12 pool, hard cap 8/16).
    #[serde(default)]
    pub allow_over_cap: bool,
}

impl Default for DriveDedupeOptions {
    fn default() -> Self {
        Self {
            dry_run: true,
            path_prefix: String::new(),
            merge_duplicate_dirs: true,
            dedupe_identical_files: true,
            size_mismatch_policy: SizeMismatchPolicy::KeepLargest,
            clean_zero_byte_files: true,
            clean_empty_dirs: true,
            write_pool_id: String::new(),
            concurrency: 0,
            allow_over_cap: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DedupeActionItem {
    /// "merge_dir" | "move_child" | "trash_dup_dir" | "trash_identical_file" | "trash_smaller_file" | "trash_zero_file" | "rename_conflict_file" | "trash_empty_dir" | "skip_mismatch"
    pub kind: String,
    pub path: String,
    pub node_id: String,
    pub detail: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DriveDedupeReport {
    pub drive_id: String,
    pub drive_name: String,
    pub dry_run: bool,
    pub duration_ms: u128,
    pub dirs_merged: usize,
    pub children_moved: usize,
    pub duplicate_dirs_trashed: usize,
    pub identical_files_trashed: usize,
    pub mismatch_files_trashed: usize,
    pub mismatch_files_renamed: usize,
    pub mismatch_groups_skipped: usize,
    pub zero_byte_files_trashed: usize,
    pub empty_dirs_trashed: usize,
    pub remaining_duplicate_groups: usize,
    pub actions: Vec<DedupeActionItem>,
    pub errors: Vec<String>,
}

pub fn is_truly_zero_byte_file(node: &CloudNode) -> bool {
    !node.is_dir
        && node.size == 0
        && !node.mime_type.starts_with("application/vnd.google-apps.")
        && node.shortcut_target_id.is_empty()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RealtimeLogEvent {
    pub id: u64,
    pub timestamp: DateTime<Utc>,
    pub level: String,
    pub scope: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveJob {
    pub id: String,
    /// "task_sync" | "tree_pull" | "drive_inc" | "drive_dedupe" | "workflow"
    pub kind: String,
    pub target_id: String,
    pub target_name: String,
    pub action_label: String,
    pub phase: String,
    pub processed: usize,
    pub total: Option<usize>,
    pub started_at: DateTime<Utc>,
    #[serde(default)]
    pub elapsed_seconds: u64,
    /// "running" | "paused" | "cancelling"
    #[serde(default = "default_job_state")]
    pub state: String,
    #[serde(default)]
    pub can_pause: bool,
    #[serde(default)]
    pub can_cancel: bool,
}

fn default_job_state() -> String {
    "running".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRunStartResponse {
    pub started: bool,
    pub job_id: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskRunJobOutcome {
    pub job_id: String,
    pub task_id: String,
    pub task_name: String,
    /// "running" | "completed" | "failed"
    pub status: String,
    pub stats: Option<SyncExecutionStats>,
    pub error: Option<String>,
    pub finished_at: Option<DateTime<Utc>>,
}
