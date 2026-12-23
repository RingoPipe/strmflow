use serde::{Deserialize, Serialize};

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
    #[serde(default = "super::defaults::default_archive_format")]
    pub format: String,
    #[serde(default)]
    pub archive_name: Option<String>,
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

#[derive(Debug, Clone, Deserialize)]
pub struct FmMoveApiReq {
    #[serde(flatten)]
    pub transfer: FmTransferReq,
    #[serde(default)]
    pub migration: Option<crate::engine::media_migrate::FmMoveMigrationOpts>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FmMoveApiResp {
    #[serde(flatten)]
    pub op: FmOpResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub migration_summary: Option<crate::engine::media_migrate::FmMoveMigrationSummary>,
}
