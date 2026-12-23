use crate::models::{CloudLinkType, MetaConflictPolicy, MetaDownloadSource, StrmMode};
use serde::{Deserialize, Serialize};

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
    #[serde(default = "super::defaults::default_true")]
    pub dry_run: bool,
    #[serde(default = "super::defaults::default_true")]
    pub clean_empty_dirs: bool,
    #[serde(default = "super::defaults::default_true")]
    pub clean_orphan_metas: bool,
    #[serde(default = "super::defaults::default_true")]
    pub clean_zero_files: bool,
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
