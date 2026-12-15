use crate::models::{CloudLinkType, MetaConflictPolicy, MetaDownloadSource, StrmMode};
use serde::{Deserialize, Serialize};

// ============================================================================
// Request / Response DTOs
// ============================================================================

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmStorageMedium {
    pub id: String,
    /// "local" | "gdrive"
    pub medium: String,
    /// "local" | "mount" | "gdrive"
    pub group: String,
    pub label: String,
    pub subtitle: String,
    pub root_path: String,
    pub drive_id: String,
    pub read_only: bool,
    pub removable: bool,
    #[serde(default = "default_true")]
    pub exists: bool,
    #[serde(default)]
    pub account_name: String,
    #[serde(default)]
    pub account_email: String,
    #[serde(default)]
    pub pool_name: String,
    #[serde(default)]
    pub pool_size: usize,
    #[serde(default)]
    pub pool_projects: usize,
    #[serde(default)]
    pub read_stream_summary: String,
    #[serde(default)]
    pub write_stream_summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmBreadcrumb {
    pub id: String,
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmEntry {
    pub id: String,
    pub name: String,
    pub path: String,
    pub parent_id: String,
    pub is_dir: bool,
    pub size: i64,
    pub modified_time: i64,
    pub ext: String,
    /// "dir" | "video" | "strm" | "subtitle" | "image" | "text" | "other"
    pub media_kind: String,
    #[serde(default)]
    pub strm_target: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmListResp {
    pub medium: String,
    pub drive_id: String,
    pub current_id: String,
    pub current_path: String,
    /// "local" | "tree" | "live_api"
    pub source: String,
    pub read_only: bool,
    #[serde(default)]
    pub account_name: String,
    #[serde(default)]
    pub account_email: String,
    #[serde(default)]
    pub pool_name: String,
    #[serde(default)]
    pub pool_size: usize,
    #[serde(default)]
    pub pool_projects: usize,
    #[serde(default)]
    pub read_stream_summary: String,
    #[serde(default)]
    pub write_stream_summary: String,
    pub breadcrumbs: Vec<FmBreadcrumb>,
    pub entries: Vec<FmEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmSearchResp {
    pub medium: String,
    pub query: String,
    pub truncated: bool,
    pub entries: Vec<FmEntry>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmListQuery {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub folder_id: String,
    #[serde(default)]
    pub live: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmSearchQuery {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    #[serde(default)]
    pub root_path: String,
    pub q: String,
    #[serde(default = "default_all_str")]
    pub kind: String,
    #[serde(default = "default_search_limit")]
    pub limit: usize,
}

fn default_all_str() -> String {
    "all".to_string()
}
fn default_search_limit() -> usize {
    200
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmMkdirReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    #[serde(default)]
    pub parent_path: String,
    #[serde(default)]
    pub parent_id: String,
    pub name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmRenameReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub item_id: String,
    pub new_name: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmDeleteReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub item_ids: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmDownloadArchiveReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub item_ids: Vec<String>,
    /// "zip" | "zip_store" | "tar_gz" | "tar"
    #[serde(default = "default_archive_format")]
    pub format: String,
    #[serde(default)]
    pub archive_name: Option<String>,
}

fn default_archive_format() -> String {
    "zip".to_string()
}

#[derive(Debug, Clone, Serialize)]
pub struct FmDownloadArchivePrepareResp {
    pub token: String,
    pub download_url: String,
    pub filename: String,
    pub format: String,
    pub file_count: usize,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmTransferReq {
    pub src_medium: String,
    #[serde(default)]
    pub src_drive_id: String,
    pub item_ids: Vec<String>,
    pub dst_medium: String,
    #[serde(default)]
    pub dst_drive_id: String,
    #[serde(default)]
    pub dst_path: String,
    #[serde(default)]
    pub dst_folder_id: String,
    /// Only used by copy/move: if true, delete source after successful cross-medium transfer
    #[serde(default)]
    pub delete_source: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmOpResult {
    pub succeeded: usize,
    pub failed: usize,
    pub messages: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmRenameTemplateToken {
    /// "field" | "text"
    pub kind: String,
    pub value: String,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub optional: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmBatchRenameRule {
    /// "template" | "replace" | "affix" | "episode" | "sequence"
    pub mode: String,
    #[serde(default)]
    pub find: String,
    #[serde(default)]
    pub replace: String,
    #[serde(default)]
    pub use_regex: bool,
    #[serde(default)]
    pub case_sensitive: bool,
    #[serde(default)]
    pub include_ext: bool,
    #[serde(default)]
    pub prefix: String,
    #[serde(default)]
    pub suffix: String,
    #[serde(default)]
    pub trim_start: usize,
    #[serde(default)]
    pub trim_end: usize,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub ep_offset: i32,
    #[serde(default = "default_ep_pad")]
    pub ep_pad: usize,
    #[serde(default)]
    pub keep_tags: bool,
    #[serde(default = "default_seq_start")]
    pub start_num: usize,
    #[serde(default = "default_seq_step")]
    pub step: usize,
    #[serde(default = "default_seq_template")]
    pub template: String,
    #[serde(default)]
    pub template_tokens: Vec<FmRenameTemplateToken>,
    #[serde(default)]
    pub field_overrides: std::collections::HashMap<String, String>,
}

fn default_ep_pad() -> usize {
    2
}
fn default_seq_start() -> usize {
    1
}
fn default_seq_step() -> usize {
    1
}
fn default_seq_template() -> String {
    "{title} {num}{ext}".to_string()
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmBatchRenameItemInput {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub is_dir: bool,
    #[serde(default)]
    pub parent_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmBatchRenamePreviewReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub items: Vec<FmBatchRenameItemInput>,
    pub rule: FmBatchRenameRule,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FmBatchRenamePreviewRow {
    pub id: String,
    pub old_name: String,
    pub new_name: String,
    pub changed: bool,
    pub conflict: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmBatchRenameExecuteReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub items: Vec<FmBatchRenamePreviewRow>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmPreviewQuery {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub item_id: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmDownloadQuery {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub item_id: String,
    /// Optional download mode: "" / "proxy" (server stream) or "direct" (302 Google Drive CDN)
    #[serde(default)]
    pub mode: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmDirectLinkResp {
    pub url: String,
    pub filename: String,
    pub expires_in_seconds: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmPreviewResp {
    pub name: String,
    pub path: String,
    /// "text" | "image" | "binary"
    pub preview_kind: String,
    pub ext: String,
    pub size: i64,
    pub editable: bool,
    pub content: String,
    pub strm_target_exists: Option<bool>,
    pub strm_target_note: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmSaveContentReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub item_id: String,
    pub content: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmSyncSelectedReq {
    pub drive_id: String,
    pub item_ids: Vec<String>,
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub output_dir: String,
    #[serde(default)]
    pub local_mount_root: Option<String>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub strm_mode: Option<StrmMode>,
    #[serde(default)]
    pub cloud_link_type: Option<CloudLinkType>,
    #[serde(default)]
    pub cloud_base_url: Option<String>,
    #[serde(default)]
    pub cloud_url_suffix: Option<String>,
    #[serde(default)]
    pub strm_strip_prefix: Option<String>,
    #[serde(default)]
    pub strm_exts: Option<String>,
    #[serde(default)]
    pub min_video_size_mb: Option<u64>,
    #[serde(default)]
    pub exclude_keywords: Option<String>,
    #[serde(default)]
    pub skip_bdmv_fragments: Option<bool>,
    #[serde(default, alias = "force_overwrite")]
    pub force_overwrite_strm: Option<bool>,
    #[serde(default)]
    pub download_missing_meta: Option<bool>,
    #[serde(default)]
    pub meta_download_source: Option<MetaDownloadSource>,
    #[serde(default)]
    pub meta_exts: Option<String>,
    #[serde(default)]
    pub conflict_policy: Option<MetaConflictPolicy>,
    #[serde(default)]
    pub upload_meta_whitelist: Option<String>,
    #[serde(default)]
    pub notify_emby: bool,
    #[serde(default)]
    pub notify_rclone: bool,
    #[serde(default)]
    pub concurrency: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmSyncSelectedResp {
    pub dry_run: bool,
    pub output_dir: String,
    pub succeeded: usize,
    pub failed: usize,
    pub strm_created: usize,
    pub strm_updated: usize,
    pub meta_downloaded: usize,
    pub meta_uploaded: usize,
    pub skipped: usize,
    pub messages: Vec<String>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmCompareStrmReq {
    pub drive_id: String,
    #[serde(default)]
    pub folder_id: String,
    #[serde(default)]
    pub task_id: String,
    #[serde(default)]
    pub local_strm_dir: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmCompareMissingItem {
    pub node_id: String,
    pub rel_path: String,
    pub size: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmCompareOrphanItem {
    pub local_path: String,
    pub rel_path: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmCompareStrmResp {
    pub cloud_path: String,
    pub local_strm_dir: String,
    pub matched_count: usize,
    pub missing_local: Vec<FmCompareMissingItem>,
    pub orphan_local: Vec<FmCompareOrphanItem>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmNotifyRefreshReq {
    pub medium: String,
    #[serde(default)]
    pub drive_id: String,
    pub paths: Vec<String>,
    #[serde(default)]
    pub refresh_rclone: bool,
    #[serde(default)]
    pub refresh_emby: bool,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmLocalOrganizeReq {
    pub root_path: String,
    #[serde(default = "default_true_b")]
    pub dry_run: bool,
    #[serde(default = "default_true_b")]
    pub clean_empty_dirs: bool,
    #[serde(default = "default_true_b")]
    pub clean_orphan_metas: bool,
    #[serde(default = "default_true_b")]
    pub clean_zero_files: bool,
}

fn default_true_b() -> bool {
    true
}

#[derive(Debug, Clone, Serialize)]
pub struct FmLocalOrganizeItem {
    /// "empty_dir" | "orphan_meta" | "zero_file"
    pub kind: String,
    pub path: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmLocalOrganizeResp {
    pub root_path: String,
    pub dry_run: bool,
    pub empty_dirs: usize,
    pub orphan_metas: usize,
    pub zero_files: usize,
    pub deleted_total: usize,
    pub items: Vec<FmLocalOrganizeItem>,
    pub errors: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmAddRootReq {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmInitRootReq {
    pub path: String,
}
