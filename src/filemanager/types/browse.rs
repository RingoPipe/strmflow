use serde::{Deserialize, Serialize};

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
    #[serde(default = "super::defaults::default_true")]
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
    #[serde(default = "super::defaults::default_all_str")]
    pub kind: String,
    #[serde(default = "super::defaults::default_search_limit")]
    pub limit: usize,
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
pub struct FmAddRootReq {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct FmInitRootReq {
    pub path: String,
}
