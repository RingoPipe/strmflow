use crate::db::Database;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::metadata::{
    compute_file_md5, evaluate_alive_metadata, is_stream_tech_cache, AliveMetaDecision,
    AliveMetaInput,
};
use crate::metadata_transfer::{
    MetaDownloadItem, MetaDownloadOptions, MetaReadPool, MetaUploadItem, MetaUploadOptions,
    MetaWritePool, MetadataTransferPipeline,
};
use crate::models::*;
use crate::path_utils::join_rel_path;
use crate::strm::*;
use anyhow::{anyhow, bail, Result};
use axum::body::{Body, Bytes};
use futures::StreamExt;
use regex::{Regex, RegexBuilder};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;
use tokio::io::AsyncReadExt;
use tokio::sync::Semaphore;
use walkdir::WalkDir;

const VIDEO_EXTS: &[&str] = &[
    ".mkv", ".mp4", ".avi", ".ts", ".m2ts", ".iso", ".mov", ".wmv", ".flv", ".rmvb", ".webm",
];
const SUB_EXTS: &[&str] = &[".ass", ".srt", ".ssa", ".sup", ".sub", ".vtt"];
const IMG_EXTS: &[&str] = &[".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".gif"];
const TEXT_EXTS: &[&str] = &[
    ".strm", ".nfo", ".xml", ".json", ".txt", ".ass", ".srt", ".ssa", ".vtt", ".log", ".ini",
    ".conf", ".yaml", ".yml", ".md",
];
const META_ORGANIZE_EXTS: &[&str] = &[
    ".nfo", ".jpg", ".jpeg", ".png", ".webp", ".tbn", ".svg", ".ass", ".srt", ".ssa", ".sup",
];
const SHOW_ROOT_META_NAMES: &[&str] = &[
    "tvshow.nfo",
    "poster.jpg",
    "poster.png",
    "fanart.jpg",
    "fanart.png",
    "banner.jpg",
    "clearlogo.png",
    "clearart.png",
    "landscape.jpg",
    "thumb.jpg",
    "folder.jpg",
];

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
pub struct FmBatchRenameRule {
    /// "replace" | "affix" | "episode" | "sequence"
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

// ============================================================================
// Pure Helpers (Path Guard, Media Kind, Smart Batch Rename)
// ============================================================================

pub fn classify_media_kind(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (String::new(), "dir".to_string());
    }
    let ext = file_ext_lower(name);
    let kind = if ext == ".strm" {
        "strm"
    } else if VIDEO_EXTS.contains(&ext.as_str()) {
        "video"
    } else if SUB_EXTS.contains(&ext.as_str()) {
        "subtitle"
    } else if IMG_EXTS.contains(&ext.as_str()) {
        "image"
    } else if TEXT_EXTS.contains(&ext.as_str()) {
        "text"
    } else {
        "other"
    };
    (ext, kind.to_string())
}

pub fn validate_single_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        bail!("文件名 '{}' 不合法（不能包含路径分隔符或为空）", name);
    }
    Ok(trimmed.to_string())
}

pub const ACCESS_DENIED_PREFIX: &str = "访问被拒绝：";

pub fn is_access_denied_error(msg: &str) -> bool {
    msg.starts_with(ACCESS_DENIED_PREFIX)
}

const PROTECTED_UNIX_ROOTS: &[&str] = &[
    "/bin", "/boot", "/dev", "/etc", "/lib", "/lib64", "/proc", "/root", "/run", "/sbin", "/sys",
    "/usr", "/var",
];

fn lexical_normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Prefix(pref) => out.push(pref.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    // Only push `..` for relative paths when we can't pop further
                    if !p.is_absolute() {
                        out.push("..");
                    }
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

/// Strips Windows extended-length verbatim prefixes (`\\?\`, `\\?\UNC\`, `//?/`, `//?/UNC/`)
/// so canonicalized paths work consistently in protected-path checks, breadcrumbs, and JSON output.
pub fn strip_windows_verbatim_prefix_str(raw: &str) -> String {
    if let Some(rest) = raw
        .strip_prefix(r"\\?\UNC\")
        .or_else(|| raw.strip_prefix(r"\\?\unc\"))
    {
        return format!(r"\\{}", rest);
    }
    if let Some(rest) = raw
        .strip_prefix("//?/UNC/")
        .or_else(|| raw.strip_prefix("//?/unc/"))
    {
        return format!("//{}", rest);
    }
    if let Some(rest) = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
    {
        return rest.to_string();
    }
    raw.to_string()
}

pub fn strip_windows_verbatim_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let stripped = strip_windows_verbatim_prefix_str(&s);
    if stripped.len() == s.len() {
        p.to_path_buf()
    } else {
        PathBuf::from(stripped)
    }
}

pub fn canonicalize_clean(p: &Path) -> std::io::Result<PathBuf> {
    std::fs::canonicalize(p).map(|c| strip_windows_verbatim_prefix(&c))
}

pub fn path_to_display_slash(p: &Path) -> String {
    strip_windows_verbatim_prefix_str(&p.to_string_lossy()).replace('\\', "/")
}

fn is_windows_drive_root_str(trimmed: &str) -> bool {
    trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
}

fn resolve_best_effort_canonical(p: &Path) -> PathBuf {
    let clean_p = strip_windows_verbatim_prefix(p);
    if let Ok(canon) = canonicalize_clean(&clean_p) {
        return canon;
    }
    let norm = lexical_normalize(&clean_p);
    let mut suffix: Vec<OsString> = Vec::new();
    let mut cur = norm.as_path();
    while !cur.as_os_str().is_empty() {
        if let Ok(canon) = canonicalize_clean(cur) {
            let mut full = canon;
            for seg in suffix.into_iter().rev() {
                full.push(seg);
            }
            return full;
        }
        let Some(fname) = cur.file_name() else {
            break;
        };
        suffix.push(fname.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    norm
}

pub fn is_protected_system_path_lexical(p: &Path) -> bool {
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    if norm_str.is_empty() || norm_str == "/" {
        return true;
    }
    if is_windows_drive_root_str(norm_str) {
        return true;
    }

    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    let cs = path_to_display_slash(&lex);
    let ctrim = cs.trim().trim_end_matches('/');
    if ctrim.is_empty() || ctrim == "/" {
        return true;
    }
    if is_windows_drive_root_str(ctrim) {
        return true;
    }
    for sys in PROTECTED_UNIX_ROOTS {
        if lex.starts_with(Path::new(sys)) {
            return true;
        }
    }
    false
}

pub fn is_protected_system_path(p: &Path) -> bool {
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    if norm_str.is_empty() || norm_str == "/" {
        return true;
    }
    // Windows drive root like "C:" or "E:" (including after stripping `\\?\` / `//?/`)
    if is_windows_drive_root_str(norm_str) {
        return true;
    }

    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    let canon = resolve_best_effort_canonical(&clean_p);

    for candidate in [&lex, &canon] {
        let cs = path_to_display_slash(candidate);
        let ctrim = cs.trim().trim_end_matches('/');
        if ctrim.is_empty() || ctrim == "/" {
            return true;
        }
        if is_windows_drive_root_str(ctrim) {
            return true;
        }
        for sys in PROTECTED_UNIX_ROOTS {
            let sys_p = Path::new(sys);
            if candidate.starts_with(sys_p) {
                return true;
            }
            if let Ok(canon_sys) = canonicalize_clean(sys_p) {
                if candidate.starts_with(&canon_sys) {
                    return true;
                }
            }
        }
    }
    false
}

fn is_in_data_dir_lexical(data_dir: Option<&Path>, p: &Path) -> bool {
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(p));
    let clean_dd = lexical_normalize(&strip_windows_verbatim_prefix(data_dir));
    clean_p == clean_dd || clean_p.starts_with(&clean_dd)
}

fn is_in_data_dir_path(data_dir: Option<&Path>, p: &Path) -> bool {
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = strip_windows_verbatim_prefix(p);
    let clean_dd = strip_windows_verbatim_prefix(data_dir);
    if clean_p == clean_dd || clean_p.starts_with(&clean_dd) {
        return true;
    }
    if let Ok(canon_dd) = canonicalize_clean(&clean_dd) {
        if clean_p == canon_dd || clean_p.starts_with(&canon_dd) {
            return true;
        }
    }
    false
}

pub fn is_in_data_dir(coord: &SyncCoordinator, p: &Path) -> bool {
    is_in_data_dir_path(coord.db.data_dir(), p)
}

pub fn has_operator_allowed_local_roots(coord: &SyncCoordinator) -> bool {
    coord
        .allowed_local_roots
        .iter()
        .any(|p| !p.to_string_lossy().trim().is_empty())
}

fn resolve_operator_allowed_local_bases_for_policy(
    data_dir: Option<&Path>,
    allowed_local_roots: &[PathBuf],
) -> Vec<PathBuf> {
    let mut bases: Vec<PathBuf> = Vec::new();
    for raw in allowed_local_roots {
        let raw_s = raw.to_string_lossy();
        let trimmed = raw_s.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(canon) = canonicalize_clean(Path::new(trimmed)) else {
            continue;
        };
        if !canon.is_dir() {
            continue;
        }
        if is_protected_system_path(&canon) || is_in_data_dir_path(data_dir, &canon) {
            continue;
        }
        if !bases.contains(&canon) {
            bases.push(canon);
        }
    }
    bases
}

pub fn resolve_operator_allowed_local_bases(coord: &SyncCoordinator) -> Vec<PathBuf> {
    resolve_operator_allowed_local_bases_for_policy(coord.db.data_dir(), &coord.allowed_local_roots)
}

fn resolve_nonexistent_path_from_ancestor_inner(
    trimmed: &str,
    require_ancestor_dir: bool,
) -> Result<(PathBuf, PathBuf)> {
    let stripped = strip_trailing_separators(Path::new(trimmed));
    let path = stripped.as_path();
    let mut suffix: Vec<OsString> = Vec::new();
    let mut cur = path;
    loop {
        if std::fs::symlink_metadata(cur).is_ok() {
            break;
        }
        let Some(fname) = cur.file_name() else {
            bail!(
                "{}路径 '{}' 包含非法遍历或不在允许的本地根目录范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        };
        suffix.push(fname.to_os_string());
        let Some(parent) = cur.parent() else {
            bail!(
                "{}路径 '{}' 不在允许的本地根目录范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        };
        if parent == cur || parent.as_os_str().is_empty() {
            bail!(
                "{}路径 '{}' 不在允许的本地根目录范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        cur = parent;
    }

    // Reject any `..`, root, or prefix components in the non-existent suffix
    let rel_suffix = path.strip_prefix(cur).map_err(|_| {
        anyhow!(
            "{}路径 '{}' 包含非法遍历组件",
            ACCESS_DENIED_PREFIX,
            trimmed
        )
    })?;
    for comp in rel_suffix.components() {
        match comp {
            Component::Normal(_) | Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                bail!(
                    "{}路径 '{}' 包含禁止的父目录遍历组件",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
        }
    }

    let canon_ancestor = canonicalize_clean(cur).map_err(|_| {
        anyhow!(
            "{}祖先目录不可访问或符号链接无效: '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        )
    })?;
    if require_ancestor_dir && !canon_ancestor.is_dir() {
        bail!(
            "父路径 '{}' 不是目录",
            path_to_display_slash(&canon_ancestor)
        );
    }

    let mut resolved = canon_ancestor.clone();
    for seg in suffix.into_iter().rev() {
        resolved.push(seg);
    }
    Ok((canon_ancestor, resolved))
}

fn resolve_nonexistent_path_from_ancestor(trimmed: &str) -> Result<(PathBuf, PathBuf)> {
    resolve_nonexistent_path_from_ancestor_inner(trimmed, true)
}

/// Strips trailing path separators (`/` and `\`) and trailing `/.` / `\.` segments
/// while preserving filesystem roots (`/` and Windows drive roots like `C:\`, `C:/`, `\\?\C:\`).
/// This prevents POSIX `lstat()` (`std::fs::symlink_metadata`) from dereferencing a symlinked
/// directory when a trailing slash is present (e.g. `/allowed/link_in/`).
pub fn strip_trailing_separators(p: &Path) -> PathBuf {
    let Some(s) = p.to_str() else {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let bytes = p.as_os_str().as_bytes();
            let trimmed = match bytes.iter().rposition(|&b| b != b'/') {
                Some(last_non_slash) => &bytes[..=last_non_slash],
                None if !bytes.is_empty() => &bytes[..1],
                None => bytes,
            };
            return PathBuf::from(std::ffi::OsStr::from_bytes(trimmed));
        }
        #[cfg(not(unix))]
        {
            return p.to_path_buf();
        }
    };
    if s.is_empty() {
        return PathBuf::new();
    }
    let mut cur = s;
    loop {
        let next = cur.trim_end_matches(['/', '\\']);
        if let Some(without_dot) = next.strip_suffix("/.").or_else(|| next.strip_suffix(r"\.")) {
            if !without_dot.is_empty() {
                cur = without_dot;
                continue;
            }
        }
        cur = next;
        break;
    }
    if cur.is_empty() {
        // Path was all separators (e.g. "/" or "///" or "\")
        let first = if s.starts_with('\\') { "\\" } else { "/" };
        return PathBuf::from(first);
    }
    // Preserve Windows drive root like "C:\", "C:/", "\\?\C:\"
    if is_windows_drive_root_str(cur)
        || cur
            .strip_prefix(r"\\?\")
            .or_else(|| cur.strip_prefix("//?/"))
            .is_some_and(is_windows_drive_root_str)
    {
        if let Some(rest) = s.get(cur.len()..) {
            if rest.starts_with('\\') {
                return PathBuf::from(format!(r"{}\", cur));
            }
            if rest.starts_with('/') {
                return PathBuf::from(format!("{}/", cur));
            }
        }
        return PathBuf::from(cur);
    }
    PathBuf::from(cur)
}

/// Returns `true` if `p` itself is a symlink, safely stripping trailing separators
/// so POSIX `lstat()` does not follow a trailing `/` on symlinked directories.
pub fn is_direct_symlink(p: &Path) -> bool {
    let stripped = strip_trailing_separators(p);
    std::fs::symlink_metadata(&stripped)
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Returns the canonical path of the default `./logs` directory relative to the
/// process working directory (e.g. `/app/logs` in Docker).
fn default_log_dir_canonical() -> Option<PathBuf> {
    let default_raw = crate::models::LoggingConfig::default().log_dir;
    let default_rel = Path::new(default_raw.trim());
    let cwd = std::env::current_dir().ok()?;
    let canon_cwd = canonicalize_clean(&cwd).ok()?;
    let mut resolved = canon_cwd;
    for comp in default_rel.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => resolved.push(seg),
            _ => return None,
        }
    }
    Some(resolved)
}

/// Validates a configured local root (for `POST /api/fm/roots`, `PUT /api/config`,
/// `POST/PUT /api/tasks`, and `collect_allowed_local_roots`).
/// Always blocks protected system paths and `--data-dir`. When `STRMFLOW_ALLOWED_LOCAL_ROOTS`
/// is explicitly configured, also requires the path (or its nearest existing ancestor + target
/// when `require_existing` is false) to fall within the operator allowlist.
pub fn validate_configured_local_root(
    coord: &SyncCoordinator,
    raw_path: &str,
    require_existing: bool,
) -> Result<PathBuf> {
    validate_local_root_inner(coord, raw_path, require_existing, None)
}

fn validate_local_root_inner(
    coord: &SyncCoordinator,
    raw_path: &str,
    require_existing: bool,
    extra_allowed_exact: Option<&Path>,
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let path = Path::new(trimmed);
    if is_protected_system_path(path) {
        bail!(
            "{}禁止将受保护的系统目录 '{}' 配置为本地根目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let operator_restricted = has_operator_allowed_local_roots(coord);
    let operator_bases = if operator_restricted {
        resolve_operator_allowed_local_bases(coord)
    } else {
        Vec::new()
    };

    let stripped = strip_trailing_separators(path);
    if std::fs::symlink_metadata(&stripped).is_ok() {
        let canon = canonicalize_clean(&stripped)
            .map_err(|_| anyhow!("{}无法解析目录 '{}'", ACCESS_DENIED_PREFIX, trimmed))?;
        if !canon.is_dir() {
            bail!("目录 '{}' 不是文件夹", trimmed);
        }
        if is_protected_system_path(&canon) {
            bail!(
                "{}禁止将受保护的系统目录 '{}' 配置为本地根目录",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        if is_in_data_dir(coord, &canon) {
            bail!(
                "{}禁止将应用数据目录 '{}' 配置为本地根目录",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        let allowed_by_extra = extra_allowed_exact.is_some_and(|extra| canon == extra);
        if operator_restricted
            && !allowed_by_extra
            && (operator_bases.is_empty()
                || !operator_bases.iter().any(|base| canon.starts_with(base)))
        {
            bail!(
                "{}目录 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        return Ok(canon);
    }

    if require_existing {
        bail!("目录 '{}' 不存在或不是文件夹", trimmed);
    }

    let (canon_ancestor, resolved) = resolve_nonexistent_path_from_ancestor(trimmed)?;
    if is_protected_system_path(&resolved) {
        bail!(
            "{}禁止将受保护的系统目录 '{}' 配置为本地根目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir(coord, &canon_ancestor) || is_in_data_dir(coord, &resolved) {
        bail!(
            "{}禁止将应用数据目录 '{}' 配置为本地根目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let allowed_by_extra = extra_allowed_exact.is_some_and(|extra| resolved == extra);
    if operator_restricted
        && !allowed_by_extra
        && (operator_bases.is_empty()
            || !operator_bases
                .iter()
                .any(|base| canon_ancestor.starts_with(base) && resolved.starts_with(base)))
    {
        bail!(
            "{}目录 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(resolved)
}

/// Validates a configured `logging.log_dir` path against protected system paths,
/// `--data-dir`, direct symlinks (including trailing-slash symlinks), and operator
/// `STRMFLOW_ALLOWED_LOCAL_ROOTS`, while explicitly permitting the canonical default
/// `./logs` directory so self-hosted / Docker deployments work out of the box when
/// `STRMFLOW_ALLOWED_LOCAL_ROOTS` is set.
pub fn validate_log_dir(coord: &SyncCoordinator, raw_path: &str) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}日志目录不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let path = Path::new(trimmed);
    if is_direct_symlink(path) {
        bail!(
            "{}禁止将符号链接 '{}' 配置为日志目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let default_log_dir = default_log_dir_canonical();
    validate_local_root_inner(coord, trimmed, false, default_log_dir.as_deref())
}

/// Snapshot of the mount `sign_file` confinement policy that can be safely moved
/// into `tokio::task::spawn_blocking` without holding references to `SyncCoordinator`.
#[derive(Clone, Debug)]
pub struct MountSignFilePolicy {
    pub data_dir: Option<PathBuf>,
    pub allowed_local_roots: Vec<PathBuf>,
}

impl MountSignFilePolicy {
    pub fn from_coordinator(coord: &SyncCoordinator) -> Self {
        Self {
            data_dir: coord.db.data_dir().map(Path::to_path_buf),
            allowed_local_roots: coord.allowed_local_roots.clone(),
        }
    }

    pub fn has_operator_restrictions(&self) -> bool {
        self.allowed_local_roots
            .iter()
            .any(|p| !p.to_string_lossy().trim().is_empty())
    }
}

fn has_parent_dir_component(trimmed: &str) -> bool {
    let normalized = trimmed.replace('\\', "/");
    Path::new(trimmed)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
        || Path::new(&normalized)
            .components()
            .any(|c| matches!(c, Component::ParentDir))
}

/// Purely lexical mount `sign_file` policy check (zero filesystem I/O).
/// Always rejects empty/control characters, `..` traversal, protected system paths,
/// and `--data-dir` paths so it is safe to run on Tokio worker threads even when
/// FUSE mounts are stalled.
pub fn validate_mount_sign_file_lexical(
    policy: &MountSignFilePolicy,
    raw_path: &str,
) -> Result<()> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
        bail!("{}标志文件路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    if has_parent_dir_component(trimmed) {
        bail!(
            "{}标志文件路径 '{}' 包含禁止的父目录遍历组件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let path = Path::new(trimmed);
    if is_protected_system_path_lexical(path) {
        bail!(
            "{}禁止将受保护的系统路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir_lexical(policy.data_dir.as_deref(), path) {
        bail!(
            "{}禁止将应用数据目录路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(())
}

/// Full filesystem validation for a mount-check `sign_file`, aligned with
/// `validate_configured_local_root` / `validate_log_dir`:
/// - Always blocks protected system paths, `--data-dir`, `..` traversal, and escaping/dangling symlinks
///   (including trailing-slash symlinks on Unix).
/// - Enforces `STRMFLOW_ALLOWED_LOCAL_ROOTS` (`policy.allowed_local_roots`) when configured.
/// - Allows non-system, non-data-dir paths when `STRMFLOW_ALLOWED_LOCAL_ROOTS` is unset.
/// - Permits non-existent target files within the allowed policy so downstream mount probes
///   report dropped-mount status (HTTP 400).
///
/// NOTE: Performs synchronous filesystem metadata/canonicalization calls; async callers
/// should execute this inside `spawn_blocking` (e.g. via `IntegrationDispatcher::check_mount_rule_with_policy`).
pub fn validate_mount_sign_file_with_policy(
    policy: &MountSignFilePolicy,
    raw_path: &str,
) -> Result<PathBuf> {
    validate_mount_sign_file_lexical(policy, raw_path)?;
    let trimmed = raw_path.trim();
    let path = Path::new(trimmed);

    let operator_restricted = policy.has_operator_restrictions();
    let operator_bases = if operator_restricted {
        resolve_operator_allowed_local_bases_for_policy(
            policy.data_dir.as_deref(),
            &policy.allowed_local_roots,
        )
    } else {
        Vec::new()
    };

    let stripped = strip_trailing_separators(path);
    if std::fs::symlink_metadata(&stripped).is_ok() {
        let canon = canonicalize_clean(&stripped).map_err(|_| {
            anyhow!(
                "{}符号链接 '{}' 指向无效或越界目标",
                ACCESS_DENIED_PREFIX,
                trimmed
            )
        })?;
        if is_protected_system_path(&canon) {
            bail!(
                "{}禁止将受保护的系统路径 '{}' 用作挂载标志文件",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        if is_in_data_dir_path(policy.data_dir.as_deref(), &canon) {
            bail!(
                "{}禁止将应用数据目录路径 '{}' 用作挂载标志文件",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        if operator_restricted
            && (operator_bases.is_empty()
                || !operator_bases.iter().any(|base| canon.starts_with(base)))
        {
            bail!(
                "{}标志文件路径 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        return Ok(canon);
    }

    let (canon_ancestor, resolved) = resolve_nonexistent_path_from_ancestor_inner(trimmed, false)?;
    if is_protected_system_path(&resolved) {
        bail!(
            "{}禁止将受保护的系统路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir_path(policy.data_dir.as_deref(), &canon_ancestor)
        || is_in_data_dir_path(policy.data_dir.as_deref(), &resolved)
    {
        bail!(
            "{}禁止将应用数据目录路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if operator_restricted
        && (operator_bases.is_empty()
            || !operator_bases
                .iter()
                .any(|base| canon_ancestor.starts_with(base) && resolved.starts_with(base)))
    {
        bail!(
            "{}标志文件路径 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(resolved)
}

#[allow(dead_code)]
pub fn validate_mount_sign_file(coord: &SyncCoordinator, raw_path: &str) -> Result<PathBuf> {
    let policy = MountSignFilePolicy::from_coordinator(coord);
    validate_mount_sign_file_with_policy(&policy, raw_path)
}

pub async fn collect_allowed_local_roots(coord: &SyncCoordinator) -> Result<Vec<PathBuf>> {
    let cfg = coord.db.load_config()?;
    let tasks = coord.db.list_tasks().await?;
    let coord_c = coord.clone();

    tokio::task::spawn_blocking(move || -> Result<Vec<PathBuf>> {
        let mut candidates: Vec<String> = Vec::new();
        for r in &cfg.file_manager_roots {
            if !r.path.trim().is_empty() {
                candidates.push(r.path.trim().to_string());
            }
        }
        if Path::new("/Media").exists() {
            candidates.push("/Media".to_string());
        }
        for t in &tasks {
            if !t.strm_output_dir.trim().is_empty() {
                candidates.push(t.strm_output_dir.trim().to_string());
            }
            if !t.local_mount_root.trim().is_empty() {
                candidates.push(t.local_mount_root.trim().to_string());
            }
        }
        if !cfg.strm_defaults.default_strm_output_root.trim().is_empty() {
            candidates.push(
                cfg.strm_defaults
                    .default_strm_output_root
                    .trim()
                    .to_string(),
            );
        }

        let mut roots: Vec<PathBuf> = Vec::new();
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for raw in candidates {
            let Ok(resolved) = validate_configured_local_root(&coord_c, &raw, false) else {
                continue;
            };
            if seen.insert(resolved.clone()) {
                roots.push(resolved);
            }
        }
        Ok(roots)
    })
    .await
    .map_err(|e| anyhow!("收集允许本地根目录任务异常: {}", e))?
}

pub async fn init_local_root(coord: &SyncCoordinator, raw_path: &str) -> Result<String> {
    let trimmed = raw_path.trim().to_string();
    if trimmed.is_empty() {
        bail!("目录路径不能为空");
    }
    let coord_c = coord.clone();
    let trimmed_c = trimmed.clone();
    let resolved = tokio::task::spawn_blocking(move || {
        validate_configured_local_root(&coord_c, &trimmed_c, false)
    })
    .await
    .map_err(|e| anyhow!("校验初始化根目录任务异常: {}", e))??;
    let allowed = collect_allowed_local_roots(coord).await?;
    if !allowed.iter().any(|root| root == &resolved) {
        bail!(
            "{}仅允许初始化已配置的本地根目录: '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    tokio::fs::create_dir_all(&resolved).await?;
    Ok(path_to_display_slash(&resolved))
}

fn is_path_within_allowed_roots_for_data_dir(
    data_dir: Option<&Path>,
    canonical_path: &Path,
    allowed_roots: &[PathBuf],
) -> bool {
    !is_protected_system_path(canonical_path)
        && !is_in_data_dir_path(data_dir, canonical_path)
        && allowed_roots
            .iter()
            .any(|root| canonical_path.starts_with(root))
}

fn is_path_within_allowed_roots(
    coord: &SyncCoordinator,
    canonical_path: &Path,
    allowed_roots: &[PathBuf],
) -> bool {
    is_path_within_allowed_roots_for_data_dir(coord.db.data_dir(), canonical_path, allowed_roots)
}

fn resolve_allowed_existing_path_with_roots_for_data_dir(
    data_dir: Option<&Path>,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let stripped = strip_trailing_separators(Path::new(trimmed));
    let canon = match canonicalize_clean(&stripped) {
        Ok(c) => c,
        Err(_) => {
            if std::fs::symlink_metadata(&stripped).is_ok() {
                bail!(
                    "{}符号链接 '{}' 指向无效或越界目标",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
            // Check whether the non-existent path would even fall inside an allowed root
            // so outside probes always receive an access-denied error instead of NotFound.
            let _ = resolve_allowed_target_path_with_roots_for_data_dir(
                data_dir,
                trimmed,
                allowed_roots,
            )?;
            bail!("本地路径 '{}' 不存在", trimmed);
        }
    };
    if is_protected_system_path(&canon) {
        bail!(
            "{}禁止访问受保护的系统路径 '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir_path(data_dir, &canon) {
        bail!("{}禁止访问应用数据目录 '{}'", ACCESS_DENIED_PREFIX, trimmed);
    }
    if !allowed_roots.iter().any(|root| canon.starts_with(root)) {
        bail!(
            "{}路径 '{}' 不在允许的本地根目录范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(canon)
}

fn resolve_allowed_existing_path_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    resolve_allowed_existing_path_with_roots_for_data_dir(
        coord.db.data_dir(),
        raw_path,
        allowed_roots,
    )
}

pub async fn resolve_allowed_existing_path(
    coord: &SyncCoordinator,
    raw_path: &str,
) -> Result<PathBuf> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    resolve_allowed_existing_path_with_roots(coord, raw_path, &allowed_roots)
}

fn resolve_allowed_target_path_with_roots_for_data_dir(
    data_dir: Option<&Path>,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let stripped = strip_trailing_separators(Path::new(trimmed));
    if std::fs::symlink_metadata(&stripped).is_ok() {
        let canon = canonicalize_clean(&stripped).map_err(|_| {
            anyhow!(
                "{}符号链接 '{}' 指向无效或越界目标",
                ACCESS_DENIED_PREFIX,
                trimmed
            )
        })?;
        if !is_path_within_allowed_roots_for_data_dir(data_dir, &canon, allowed_roots) {
            bail!(
                "{}路径 '{}' 不在允许的本地根目录范围内",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        return Ok(canon);
    }

    let (canon_ancestor, resolved) = resolve_nonexistent_path_from_ancestor_inner(trimmed, false)?;
    if is_in_data_dir_path(data_dir, &canon_ancestor) {
        bail!("{}禁止访问应用数据目录 '{}'", ACCESS_DENIED_PREFIX, trimmed);
    }
    if !is_path_within_allowed_roots_for_data_dir(data_dir, &resolved, allowed_roots) {
        bail!(
            "{}目标路径 '{}' 不在允许的本地根目录范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if !canon_ancestor.is_dir() {
        bail!(
            "父路径 '{}' 不是目录",
            path_to_display_slash(&canon_ancestor)
        );
    }
    Ok(resolved)
}

fn resolve_allowed_target_path_with_roots(
    coord: &SyncCoordinator,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    resolve_allowed_target_path_with_roots_for_data_dir(
        coord.db.data_dir(),
        raw_path,
        allowed_roots,
    )
}

pub async fn resolve_allowed_target_path(
    coord: &SyncCoordinator,
    raw_path: &str,
) -> Result<PathBuf> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    resolve_allowed_target_path_with_roots(coord, raw_path, &allowed_roots)
}

fn check_symlink_confined_for_data_dir(
    data_dir: Option<&Path>,
    p: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool> {
    let meta = std::fs::symlink_metadata(p)?;
    if meta.file_type().is_symlink() {
        let canon = canonicalize_clean(p).map_err(|_| {
            anyhow!(
                "{}拒绝跟随无效或越界符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            )
        })?;
        if !is_path_within_allowed_roots_for_data_dir(data_dir, &canon, allowed_roots) {
            bail!(
                "{}拒绝跟随指向允许根目录之外的符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            );
        }
        return Ok(true);
    }
    Ok(false)
}

fn check_symlink_confined(
    coord: &SyncCoordinator,
    p: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool> {
    check_symlink_confined_for_data_dir(coord.db.data_dir(), p, allowed_roots)
}

fn ensure_tree_has_no_escaping_symlinks(
    coord: &SyncCoordinator,
    root: &Path,
    allowed_roots: &[PathBuf],
) -> Result<()> {
    for entry in WalkDir::new(root).follow_links(false) {
        let entry = entry?;
        let _ = check_symlink_confined(coord, entry.path(), allowed_roots)?;
    }
    Ok(())
}

fn split_stem_ext(name: &str, is_dir: bool) -> (String, String) {
    if is_dir {
        return (name.to_string(), String::new());
    }
    if let Some(dot) = name.rfind('.') {
        if dot > 0 && dot + 1 < name.len() {
            return (name[..dot].to_string(), name[dot..].to_string());
        }
    }
    (name.to_string(), String::new())
}

fn parse_episode_parts(stem: &str) -> (String, Option<u32>, Option<i32>, String) {
    // 1. Standard S01E05 or S1E05
    if let Ok(re) = Regex::new(r"(?i)^(.*?)[.\s_-]*S(\d{1,2})E(\d{1,4})(.*)$") {
        if let Some(c) = re.captures(stem) {
            let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
            let s = c[2].parse::<u32>().ok();
            let e = c[3].parse::<i32>().ok();
            let tail = c[4].trim().to_string();
            return (title, s, e, tail);
        }
    }
    // 2. Chinese 第01集 / 第01话 / 第01話
    if let Ok(re) = Regex::new(r"^(.*?)[.\s_-]*第\s*(\d{1,4})\s*[集话話回](.*)$") {
        if let Some(c) = re.captures(stem) {
            let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
            let e = c[2].parse::<i32>().ok();
            let tail = c[3].trim().to_string();
            return (title, None, e, tail);
        }
    }
    // 3. E05 / EP05 / [05] / - 05
    if let Ok(re) = Regex::new(
        r"(?i)^(.*?)(?:[.\s_-]+EP?(\d{1,4})|\s*\[\s*(\d{1,4})\s*\]|\s+-\s+(\d{1,4}))(.*)$",
    ) {
        if let Some(c) = re.captures(stem) {
            let title = c[1].trim_matches(['.', ' ', '-', '_']).to_string();
            let ep_s = c
                .get(2)
                .or_else(|| c.get(3))
                .or_else(|| c.get(4))
                .map(|m| m.as_str());
            let e = ep_s.and_then(|v| v.parse::<i32>().ok());
            let tail = c[5].trim().to_string();
            return (title, None, e, tail);
        }
    }
    (stem.to_string(), None, None, String::new())
}

pub fn compute_batch_rename_preview(
    items: &[FmBatchRenameItemInput],
    rule: &FmBatchRenameRule,
    existing_sibling_names: &HashMap<String, HashSet<String>>,
) -> Result<Vec<FmBatchRenamePreviewRow>> {
    let compiled_re = if rule.mode == "replace" && rule.use_regex && !rule.find.is_empty() {
        Some(
            RegexBuilder::new(&rule.find)
                .case_insensitive(!rule.case_sensitive)
                .build()
                .map_err(|e| anyhow!("正则表达式语法错误: {}", e))?,
        )
    } else {
        None
    };

    let mut rows: Vec<FmBatchRenamePreviewRow> = Vec::with_capacity(items.len());
    let mut target_counts: HashMap<(String, String), usize> = HashMap::new();
    let batch_old_names_by_parent: HashMap<String, HashSet<String>> = {
        let mut m: HashMap<String, HashSet<String>> = HashMap::new();
        for it in items {
            m.entry(it.parent_id.clone())
                .or_default()
                .insert(it.name.clone());
        }
        m
    };

    for (idx, item) in items.iter().enumerate() {
        let (stem, ext) = split_stem_ext(&item.name, item.is_dir);
        let new_name = match rule.mode.as_str() {
            "replace" => {
                let subject = if rule.include_ext || item.is_dir {
                    item.name.clone()
                } else {
                    stem.clone()
                };
                let replaced = if rule.find.is_empty() {
                    subject
                } else if let Some(ref re) = compiled_re {
                    re.replace_all(&subject, rule.replace.as_str()).to_string()
                } else if rule.case_sensitive {
                    subject.replace(&rule.find, &rule.replace)
                } else {
                    let esc = regex::escape(&rule.find);
                    RegexBuilder::new(&esc)
                        .case_insensitive(true)
                        .build()
                        .map(|re| re.replace_all(&subject, rule.replace.as_str()).to_string())
                        .unwrap_or(subject)
                };
                if rule.include_ext || item.is_dir {
                    replaced
                } else {
                    format!("{}{}", replaced, ext)
                }
            }
            "affix" => {
                let chars: Vec<char> = stem.chars().collect();
                let start = rule.trim_start.min(chars.len());
                let end = chars.len().saturating_sub(rule.trim_end).max(start);
                let core: String = chars[start..end].iter().collect();
                format!("{}{}{}{}", rule.prefix, core, rule.suffix, ext)
            }
            "episode" => {
                let (det_title, det_season, det_ep, tail) = parse_episode_parts(&stem);
                let season = rule.season.or(det_season).unwrap_or(1);
                let ep_raw = det_ep.unwrap_or((idx as i32) + 1) + rule.ep_offset;
                let ep = ep_raw.max(0) as usize;
                let pad = rule.ep_pad.clamp(1, 6);
                let title = if !rule.title.trim().is_empty() {
                    rule.title.trim().to_string()
                } else if !det_title.is_empty() {
                    det_title
                } else {
                    stem.clone()
                };
                let tags = if rule.keep_tags && !tail.is_empty() {
                    if tail.starts_with('.') || tail.starts_with(' ') {
                        tail
                    } else {
                        format!(" {}", tail)
                    }
                } else {
                    String::new()
                };
                let season_s = format!("{:02}", season);
                let ep_s = format!("{:0width$}", ep, width = pad);
                let tpl = if rule.template.trim().is_empty() {
                    "{title} S{season}E{ep}{tags}{ext}"
                } else {
                    rule.template.as_str()
                };
                tpl.replace("{title}", &title)
                    .replace("{season}", &season_s)
                    .replace("{ep}", &ep_s)
                    .replace("{tags}", &tags)
                    .replace("{ext}", &ext)
            }
            "sequence" => {
                let num = rule.start_num + idx * rule.step.max(1);
                let pad = rule.ep_pad.clamp(1, 6);
                let num_s = format!("{:0width$}", num, width = pad);
                let title = if !rule.title.trim().is_empty() {
                    rule.title.trim().to_string()
                } else {
                    stem.clone()
                };
                let tpl = if rule.template.trim().is_empty() {
                    "{title} {num}{ext}"
                } else {
                    rule.template.as_str()
                };
                tpl.replace("{title}", &title)
                    .replace("{num}", &num_s)
                    .replace("{ext}", &ext)
            }
            _ => item.name.clone(),
        };

        let new_name = new_name.trim().to_string();
        let changed = new_name != item.name;
        *target_counts
            .entry((item.parent_id.clone(), new_name.clone()))
            .or_insert(0) += 1;

        rows.push(FmBatchRenamePreviewRow {
            id: item.id.clone(),
            old_name: item.name.clone(),
            new_name,
            changed,
            conflict: None,
        });
    }

    // Conflict detection pass
    for (idx, row) in rows.iter_mut().enumerate() {
        let parent_id = &items[idx].parent_id;
        if validate_single_name(&row.new_name).is_err() {
            row.conflict = Some("目标文件名不合法".into());
            continue;
        }
        if target_counts
            .get(&(parent_id.clone(), row.new_name.clone()))
            .copied()
            .unwrap_or(0)
            > 1
        {
            row.conflict = Some("批量重命名结果存在重名冲突".into());
            continue;
        }
        if row.changed {
            let exists_on_parent = existing_sibling_names
                .get(parent_id)
                .map(|set| set.contains(&row.new_name))
                .unwrap_or(false);
            let is_part_of_batch = batch_old_names_by_parent
                .get(parent_id)
                .map(|set| set.contains(&row.new_name))
                .unwrap_or(false);
            if exists_on_parent && !is_part_of_batch {
                row.conflict = Some("同目录已存在同名文件".into());
            }
        }
    }

    Ok(rows)
}

// ============================================================================
// Core File Manager Service Functions
// ============================================================================

struct FmDriveCarrierMeta {
    account_name: String,
    account_email: String,
    pool_name: String,
    pool_size: usize,
    pool_projects: usize,
    read_only: bool,
    read_stream_summary: String,
    write_stream_summary: String,
}

async fn describe_drive_carrier(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    primary_acc: Option<&GoogleAccount>,
) -> FmDriveCarrierMeta {
    let account_name = primary_acc
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "未绑定账号".into());
    let account_email = primary_acc
        .map(|a| mask_email(&a.email))
        .unwrap_or_default();

    let Some(acc) = primary_acc else {
        return FmDriveCarrierMeta {
            account_name,
            account_email,
            pool_name: String::new(),
            pool_size: 0,
            pool_projects: 0,
            read_only: true,
            read_stream_summary: "未绑定账号".into(),
            write_stream_summary: "只读（无主账号）".into(),
        };
    };

    let (read_accts, _, _, _, _) = coord.resolve_drive_read_pool(drive, acc).await;
    let pool_size = read_accts.len().max(1);
    let pool_projects = crate::gdrive::count_distinct_projects(&read_accts);
    let pool_name = if !drive.pool_id.trim().is_empty() {
        coord
            .db
            .get_pool(drive.pool_id.trim())
            .await
            .ok()
            .flatten()
            .map(|p| p.name)
            .unwrap_or_default()
    } else {
        String::new()
    };

    let dl_rec_cap = crate::gdrive::recommended_meta_download_stream_cap(pool_size, pool_projects);
    let dl_auto = crate::gdrive::auto_meta_download_streams(pool_size, pool_projects, 0);
    let read_stream_summary = if !pool_name.is_empty() && pool_size > 1 {
        format!(
            "号池「{}」({}号·{}项目) · 下载自动 {} 流 (上限 {} 流)",
            pool_name, pool_size, pool_projects, dl_auto, dl_rec_cap
        )
    } else {
        format!(
            "单账号「{}」· 下载自动 {} 流 (上限 {} 流)",
            account_name, dl_auto, dl_rec_cap
        )
    };

    let (write_accts, _, _, _) = coord.resolve_drive_write_pool(drive, acc, None, true).await;
    let write_n = write_accts.len();
    let effective_ro = acc.read_only_lock && write_n == 0;
    let write_stream_summary = if effective_ro {
        "只读锁定（仅可浏览与下载）".into()
    } else {
        let w_cap = crate::gdrive::recommended_cloud_write_stream_cap(write_n.max(1));
        let w_auto = crate::gdrive::auto_cloud_write_streams(write_n.max(1), 0);
        if write_n > 1 {
            format!(
                "可写载体 {} 号 · 写流自动 {} 流 (上限 {} 流)",
                write_n, w_auto, w_cap
            )
        } else {
            format!("单可写号 · 写流自动 {} 流 (上限 {} 流)", w_auto, w_cap)
        }
    };

    FmDriveCarrierMeta {
        account_name,
        account_email,
        pool_name,
        pool_size,
        pool_projects,
        read_only: effective_ro,
        read_stream_summary,
        write_stream_summary,
    }
}

pub async fn list_storage_media(coord: &SyncCoordinator) -> Result<Vec<FmStorageMedium>> {
    let cfg = coord.db.load_config()?;
    let (drives, accounts, tasks) = coord
        .db
        .run_blocking(move |db| {
            let drives = db.list_drives()?;
            let accounts = db.list_accounts()?;
            let tasks = db.list_tasks()?;
            Ok((drives, accounts, tasks))
        })
        .await?;

    let mut media: Vec<FmStorageMedium> = tokio::task::spawn_blocking(move || {
        let mut media: Vec<FmStorageMedium> = Vec::new();
        let mut seen_local: HashSet<String> = HashSet::new();

        let mut push_local =
            |id: String, group: &str, label: String, path_s: String, removable: bool| {
                let norm = path_s.trim().trim_end_matches(['/', '\\']).to_string();
                let norm = if norm.is_empty() && path_s.trim().starts_with('/') {
                    "/".to_string()
                } else {
                    norm
                };
                if norm.is_empty() || !seen_local.insert(norm.clone()) {
                    return;
                }
                let exists = Path::new(&norm).exists();
                media.push(FmStorageMedium {
                    id,
                    medium: "local".into(),
                    group: group.into(),
                    label,
                    subtitle: if exists {
                        norm.clone()
                    } else {
                        format!("{} (目录暂不存在)", norm)
                    },
                    root_path: norm,
                    drive_id: String::new(),
                    read_only: false,
                    removable,
                    exists,
                    account_name: String::new(),
                    account_email: String::new(),
                    pool_name: String::new(),
                    pool_size: 0,
                    pool_projects: 0,
                    read_stream_summary: String::new(),
                    write_stream_summary: String::new(),
                });
            };

        // 1. User custom local roots first
        for r in &cfg.file_manager_roots {
            push_local(r.id.clone(), "local", r.name.clone(), r.path.clone(), true);
        }

        // 2. Common container media root if present
        if Path::new("/Media").exists() {
            push_local(
                "auto-media".into(),
                "local",
                "媒体根目录 (/Media)".into(),
                "/Media".into(),
                false,
            );
        }

        // 3. Task STRM output dirs & local mount roots
        for t in &tasks {
            if !t.strm_output_dir.trim().is_empty() {
                push_local(
                    format!("task-strm-{}", t.id),
                    "local",
                    format!("STRM · {}", t.name),
                    t.strm_output_dir.clone(),
                    false,
                );
            }
            if !t.local_mount_root.trim().is_empty() {
                push_local(
                    format!("task-mnt-{}", t.id),
                    "mount",
                    format!("挂载 · {}", t.name),
                    t.local_mount_root.clone(),
                    false,
                );
            }
        }

        // 4. Default STRM output root
        if !cfg.strm_defaults.default_strm_output_root.trim().is_empty() {
            push_local(
                "default-strm".into(),
                "local",
                "默认 STRM 输出目录".into(),
                cfg.strm_defaults.default_strm_output_root.clone(),
                false,
            );
        }

        media
    })
    .await
    .map_err(|e| anyhow!("探测本地存储介质任务异常: {}", e))?;

    // 5. All Google Drive instances
    for d in drives {
        let acc = accounts.iter().find(|a| a.id == d.account_id);
        let meta = describe_drive_carrier(coord, &d, acc).await;
        let carrier_tag = if !meta.pool_name.is_empty() && meta.pool_size > 1 {
            format!("{} ({}号)", meta.pool_name, meta.pool_size)
        } else {
            meta.account_name.clone()
        };
        media.push(FmStorageMedium {
            id: format!("gd-{}", d.drive_id),
            medium: "gdrive".into(),
            group: "gdrive".into(),
            label: d.drive_name.clone(),
            subtitle: format!(
                "{} 节点 · {}{}",
                d.total_nodes,
                carrier_tag,
                if meta.read_only { " · 只读" } else { "" }
            ),
            root_path: format!("/{}", d.drive_name),
            drive_id: d.drive_id,
            read_only: meta.read_only,
            removable: false,
            exists: true,
            account_name: meta.account_name,
            account_email: meta.account_email,
            pool_name: meta.pool_name,
            pool_size: meta.pool_size,
            pool_projects: meta.pool_projects,
            read_stream_summary: meta.read_stream_summary,
            write_stream_summary: meta.write_stream_summary,
        });
    }

    Ok(media)
}

fn build_local_breadcrumbs(dir: &Path) -> Vec<FmBreadcrumb> {
    let mut crumbs = Vec::new();
    let s = path_to_display_slash(dir);
    if s.starts_with('/') {
        crumbs.push(FmBreadcrumb {
            id: "/".into(),
            name: "/".into(),
            path: "/".into(),
        });
        let mut acc = String::new();
        for seg in s.split('/').filter(|x| !x.is_empty()) {
            acc.push('/');
            acc.push_str(seg);
            crumbs.push(FmBreadcrumb {
                id: acc.clone(),
                name: seg.to_string(),
                path: acc.clone(),
            });
        }
    } else {
        // Windows path like E:/symedia/...
        let mut acc = String::new();
        for (i, seg) in s.split('/').filter(|x| !x.is_empty()).enumerate() {
            if i == 0 {
                acc = format!("{}/", seg);
            } else {
                acc = format!("{}/{}", acc.trim_end_matches('/'), seg);
            }
            crumbs.push(FmBreadcrumb {
                id: acc.clone(),
                name: seg.to_string(),
                path: acc.clone(),
            });
        }
    }
    crumbs
}

fn read_strm_first_line(p: &Path) -> Option<String> {
    let txt = std::fs::read_to_string(p).ok()?;
    let line = txt.lines().next()?.trim().to_string();
    if line.is_empty() {
        None
    } else {
        Some(line)
    }
}

pub async fn list_directory(coord: &SyncCoordinator, q: &FmListQuery) -> Result<FmListResp> {
    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let req_path = q.path.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmListResp> {
            let target = if req_path.trim().is_empty() {
                let media_canon = canonicalize_clean(Path::new("/Media")).ok();
                if let Some(mc) = media_canon.filter(|m| allowed_roots.iter().any(|r| r == m)) {
                    mc
                } else if let Some(first) = allowed_roots.first() {
                    first.clone()
                } else {
                    bail!("{}未配置任何允许访问的本地根目录", ACCESS_DENIED_PREFIX);
                }
            } else {
                resolve_allowed_existing_path_with_roots(&coord_c, req_path.trim(), &allowed_roots)?
            };
            if !target.is_dir() {
                bail!("'{}' 不是目录", path_to_display_slash(&target));
            }
            let cur_norm = path_to_display_slash(&target);
            let mut entries = Vec::new();
            for rd in std::fs::read_dir(&target)? {
                let Ok(ent) = rd else { continue };
                let p = ent.path();
                // Never expose or follow symlinks that resolve outside allowed roots or into data_dir
                if check_symlink_confined(&coord_c, &p, &allowed_roots).is_err() {
                    continue;
                }
                if let Ok(canon_child) = canonicalize_clean(&p) {
                    if !is_path_within_allowed_roots(&coord_c, &canon_child, &allowed_roots) {
                        continue;
                    }
                }
                let name = ent.file_name().to_string_lossy().to_string();
                let meta = ent.metadata().ok();
                let is_dir = meta.as_ref().map(|m| m.is_dir()).unwrap_or(false);
                let size = if is_dir {
                    0
                } else {
                    meta.as_ref().map(|m| m.len() as i64).unwrap_or(0)
                };
                let modified_time = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let (ext, media_kind) = classify_media_kind(&name, is_dir);
                let strm_target = if media_kind == "strm" {
                    read_strm_first_line(&p)
                } else {
                    None
                };
                let full_s = path_to_display_slash(&p);
                entries.push(FmEntry {
                    id: full_s.clone(),
                    name,
                    path: full_s,
                    parent_id: cur_norm.clone(),
                    is_dir,
                    size,
                    modified_time,
                    ext,
                    media_kind,
                    strm_target,
                });
            }
            entries.sort_by(|a, b| {
                b.is_dir
                    .cmp(&a.is_dir)
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            });
            Ok(FmListResp {
                medium: "local".into(),
                drive_id: String::new(),
                current_id: cur_norm.clone(),
                current_path: cur_norm,
                source: "local".into(),
                read_only: false,
                account_name: String::new(),
                account_email: String::new(),
                pool_name: String::new(),
                pool_size: 0,
                pool_projects: 0,
                read_stream_summary: String::new(),
                write_stream_summary: String::new(),
                breadcrumbs: build_local_breadcrumbs(&target),
                entries,
            })
        })
        .await
        .map_err(|e| anyhow!("本地目录浏览任务异常: {}", e))?;
    }

    // Google Drive medium (tree-first + live API option)
    let drive_id_q = q.drive_id.trim().to_string();
    let (drive, acc) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_q))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            Ok((drive, acc))
        })
        .await?;
    let fid = if q.folder_id.trim().is_empty() {
        drive.drive_id.clone()
    } else {
        q.folder_id.trim().to_string()
    };

    let (nodes, source, crumbs) = if q.live || drive.total_nodes == 0 {
        let live_nodes = coord
            .list_live_folder_children_for_drive(&drive, &acc, &fid)
            .await?;
        let drive_id_w = drive.drive_id.clone();
        let fid_w = fid.clone();
        let live_for_db = live_nodes.clone();
        let crumbs = coord
            .db
            .run_blocking_write(move |db| {
                let _ = db.replace_folder_direct_children(&drive_id_w, &fid_w, &live_for_db);
                let mut crumbs = Vec::new();
                let mut walk_id = fid_w;
                let mut guard = 0usize;
                while !walk_id.is_empty() && walk_id != drive_id_w && guard < 64 {
                    guard += 1;
                    if let Some(node) = db.get_node(&walk_id)? {
                        crumbs.push((
                            node.id.clone(),
                            Database::sanitize_drive_segment(&node.name),
                        ));
                        walk_id = node.parent_id;
                    } else {
                        break;
                    }
                }
                crumbs.reverse();
                Ok(crumbs)
            })
            .await?;
        (live_nodes, "live_api", crumbs)
    } else {
        let drive_id_r = drive.drive_id.clone();
        let fid_r = fid.clone();
        let (cached, crumbs) = coord
            .db
            .run_blocking(move |db| {
                let cached = db.browse_children(&drive_id_r, &fid_r)?;
                let mut crumbs = Vec::new();
                let mut walk_id = fid_r;
                let mut guard = 0usize;
                while !walk_id.is_empty() && walk_id != drive_id_r && guard < 64 {
                    guard += 1;
                    if let Some(node) = db.get_node(&walk_id)? {
                        crumbs.push((
                            node.id.clone(),
                            Database::sanitize_drive_segment(&node.name),
                        ));
                        walk_id = node.parent_id;
                    } else {
                        break;
                    }
                }
                crumbs.reverse();
                Ok((cached, crumbs))
            })
            .await?;
        (cached, "tree", crumbs)
    };
    let mut breadcrumbs = vec![FmBreadcrumb {
        id: drive.drive_id.clone(),
        name: drive.drive_name.clone(),
        path: format!("/{}", drive.drive_name),
    }];
    let mut acc_path = format!("/{}", drive.drive_name);
    for (nid, seg) in crumbs {
        acc_path = format!("{}/{}", acc_path, seg);
        breadcrumbs.push(FmBreadcrumb {
            id: nid,
            name: seg,
            path: acc_path.clone(),
        });
    }
    let current_path = acc_path;

    let mut entries = Vec::with_capacity(nodes.len());
    for n in nodes {
        let safe_name = Database::sanitize_drive_segment(&n.name);
        let (ext, media_kind) = classify_media_kind(&n.name, n.is_dir);
        let full_p = format!("{}/{}", current_path.trim_end_matches('/'), safe_name);
        entries.push(FmEntry {
            id: n.id,
            name: n.name,
            path: full_p,
            parent_id: fid.clone(),
            is_dir: n.is_dir,
            size: n.size,
            modified_time: n.modified_time,
            ext,
            media_kind,
            strm_target: None,
        });
    }

    let carrier = describe_drive_carrier(coord, &drive, Some(&acc)).await;
    Ok(FmListResp {
        medium: "gdrive".into(),
        drive_id: drive.drive_id,
        current_id: fid,
        current_path,
        source: source.into(),
        read_only: carrier.read_only,
        account_name: carrier.account_name,
        account_email: carrier.account_email,
        pool_name: carrier.pool_name,
        pool_size: carrier.pool_size,
        pool_projects: carrier.pool_projects,
        read_stream_summary: carrier.read_stream_summary,
        write_stream_summary: carrier.write_stream_summary,
        breadcrumbs,
        entries,
    })
}

pub async fn search_files(coord: &SyncCoordinator, q: &FmSearchQuery) -> Result<FmSearchResp> {
    if q.medium == "local" && !q.root_path.trim().is_empty() {
        let _ = resolve_allowed_existing_path(coord, q.root_path.trim()).await?;
    }
    let kw = q.q.trim();
    if kw.is_empty() {
        return Ok(FmSearchResp {
            medium: q.medium.clone(),
            query: String::new(),
            truncated: false,
            entries: Vec::new(),
        });
    }
    let limit = q.limit.clamp(1, 300);

    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let data_dir = coord.db.data_dir().map(Path::to_path_buf);
        let root_path = q.root_path.clone();
        let kw_owned = kw.to_string();
        let kind = q.kind.clone();
        return tokio::task::spawn_blocking(move || {
            let root = resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                root_path.trim(),
                &allowed_roots,
            )?;
            if !root.is_dir() {
                bail!("搜索根目录 '{}' 不是目录", root_path);
            }
            let kw_low = kw_owned.to_lowercase();
            let mut entries = Vec::new();
            let mut scanned = 0usize;
            let mut truncated = false;
            for entry in WalkDir::new(&root)
                .follow_links(false)
                .max_depth(12)
                .into_iter()
                .flatten()
            {
                if entry.depth() == 0 {
                    continue;
                }
                let p = entry.path();
                if check_symlink_confined_for_data_dir(data_dir.as_deref(), p, &allowed_roots)
                    .is_err()
                {
                    continue;
                }
                if let Ok(canon_p) = canonicalize_clean(p) {
                    if !is_path_within_allowed_roots_for_data_dir(
                        data_dir.as_deref(),
                        &canon_p,
                        &allowed_roots,
                    ) {
                        continue;
                    }
                } else {
                    continue;
                }
                scanned += 1;
                if scanned > 40_000 {
                    truncated = true;
                    break;
                }
                let name = entry.file_name().to_string_lossy().to_string();
                if !name.to_lowercase().contains(&kw_low) {
                    continue;
                }
                let is_dir = entry.file_type().is_dir();
                let (ext, media_kind) = classify_media_kind(&name, is_dir);
                let keep = match kind.as_str() {
                    "dir" => is_dir,
                    "video" => media_kind == "video",
                    "strm" => media_kind == "strm",
                    "subtitle" => media_kind == "subtitle",
                    "image" => media_kind == "image",
                    "meta" => matches!(ext.as_str(), ".nfo" | ".xml" | ".json" | ".txt"),
                    _ => true,
                };
                if !keep {
                    continue;
                }
                let meta = entry.metadata().ok();
                let size = if is_dir {
                    0
                } else {
                    meta.as_ref().map(|m| m.len() as i64).unwrap_or(0)
                };
                let modified_time = meta
                    .as_ref()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_secs() as i64)
                    .unwrap_or(0);
                let full_s = p.to_string_lossy().replace('\\', "/");
                let parent_s = p
                    .parent()
                    .map(|x| x.to_string_lossy().replace('\\', "/"))
                    .unwrap_or_default();
                let strm_target = if media_kind == "strm" {
                    read_strm_first_line(p)
                } else {
                    None
                };
                entries.push(FmEntry {
                    id: full_s.clone(),
                    name,
                    path: full_s,
                    parent_id: parent_s,
                    is_dir,
                    size,
                    modified_time,
                    ext,
                    media_kind,
                    strm_target,
                });
                if entries.len() >= limit {
                    truncated = true;
                    break;
                }
            }
            Ok(FmSearchResp {
                medium: "local".into(),
                query: kw_owned,
                truncated,
                entries,
            })
        })
        .await
        .map_err(|e| anyhow!("local search task failed: {}", e))?;
    }

    // GDrive indexed SQLite search
    let rows = coord
        .db
        .search_drive_nodes(q.drive_id.trim(), kw, q.kind.as_str(), limit + 1)
        .await?;
    let truncated = rows.len() > limit;
    let entries = rows
        .into_iter()
        .take(limit)
        .map(|(n, full_path)| {
            let (ext, media_kind) = classify_media_kind(&n.name, n.is_dir);
            FmEntry {
                id: n.id,
                name: n.name,
                path: full_path,
                parent_id: n.parent_id,
                is_dir: n.is_dir,
                size: n.size,
                modified_time: n.modified_time,
                ext,
                media_kind,
                strm_target: None,
            }
        })
        .collect();
    Ok(FmSearchResp {
        medium: "gdrive".into(),
        query: kw.to_string(),
        truncated,
        entries,
    })
}

async fn notify_rclone_paths(coord: &SyncCoordinator, hints: Vec<RcloneRefreshHint>) {
    if hints.is_empty() {
        return;
    }
    if let Ok(cfg) = coord.db.load_config() {
        let logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &hints,
                true,
            )
            .await;
        for msg in logs {
            coord.emit_log("INFO", "Rclone", msg);
        }
    }
}

async fn resolve_drive_writable_pool_or_err(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    primary_acc: &GoogleAccount,
    require_trash_move: bool,
    action_desc: &str,
) -> Result<(Vec<GoogleAccount>, String, PoolScheduleStrategy, u64)> {
    let (accts, pkey, strat, cd) = coord
        .resolve_drive_write_pool(drive, primary_acc, None, require_trash_move)
        .await;
    if accts.is_empty() {
        bail!(
            "{}目标网盘「{}」无可用可写账号（主账号已开启只读保护或权限不足且号池无可用可写账号），禁止{}",
            ACCESS_DENIED_PREFIX,
            drive.drive_name,
            action_desc
        );
    }
    Ok((accts, pkey, strat, cd))
}

pub async fn mkdir(coord: &SyncCoordinator, req: &FmMkdirReq) -> Result<FmEntry> {
    let name = validate_single_name(&req.name)?;
    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let parent_path = req.parent_path.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmEntry> {
            let parent = resolve_allowed_existing_path_with_roots(
                &coord_c,
                parent_path.trim(),
                &allowed_roots,
            )?;
            if !parent.is_dir() {
                bail!("父目录 '{}' 不是目录", parent_path);
            }
            let raw_target = parent.join(&name);
            let target = resolve_allowed_target_path_with_roots(
                &coord_c,
                &raw_target.to_string_lossy(),
                &allowed_roots,
            )?;
            if std::fs::symlink_metadata(&target).is_ok() {
                bail!("目标文件夹 '{}' 已存在", name);
            }
            std::fs::create_dir(&target)?;
            let full_s = target.to_string_lossy().replace('\\', "/");
            let parent_s = parent.to_string_lossy().replace('\\', "/");
            Ok(FmEntry {
                id: full_s.clone(),
                name,
                path: full_s,
                parent_id: parent_s,
                is_dir: true,
                size: 0,
                modified_time: chrono::Utc::now().timestamp(),
                ext: String::new(),
                media_kind: "dir".into(),
                strm_target: None,
            })
        })
        .await
        .map_err(|e| anyhow!("本地创建目录任务异常: {}", e))?;
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let (drive, acc) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            Ok((drive, acc))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, false, "创建云端文件夹").await?;
    let write_acc = &write_accts[0];
    let pid = if req.parent_id.trim().is_empty() {
        drive.drive_id.clone()
    } else {
        req.parent_id.trim().to_string()
    };
    let node = coord
        .gdrive
        .create_folder(write_acc, &drive.drive_id, &pid, &name)
        .await?;
    let node_for_db = node.clone();
    let drive_id_w = drive.drive_id.clone();
    let full_p_opt = coord
        .db
        .run_blocking_write(move |db| {
            db.upsert_node(&node_for_db)?;
            let _ = db.refresh_drive_node_count(&drive_id_w);
            Ok(db.resolve_node_path(&node_for_db.id).ok().flatten())
        })
        .await?;
    if let Some(full_p) = full_p_opt {
        notify_rclone_paths(
            coord,
            vec![RcloneRefreshHint {
                path: full_p.clone(),
                is_dir: true,
                is_deleted: false,
            }],
        )
        .await;
        return Ok(FmEntry {
            id: node.id,
            name: node.name,
            path: full_p,
            parent_id: pid,
            is_dir: true,
            size: 0,
            modified_time: node.modified_time,
            ext: String::new(),
            media_kind: "dir".into(),
            strm_target: None,
        });
    }
    Ok(FmEntry {
        id: node.id,
        name: node.name,
        path: format!("/{}/{}", drive.drive_name, name),
        parent_id: pid,
        is_dir: true,
        size: 0,
        modified_time: node.modified_time,
        ext: String::new(),
        media_kind: "dir".into(),
        strm_target: None,
    })
}

pub async fn rename_item(coord: &SyncCoordinator, req: &FmRenameReq) -> Result<()> {
    let new_name = validate_single_name(&req.new_name)?;
    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_id = req.item_id.clone();
        return tokio::task::spawn_blocking(move || -> Result<()> {
            let src =
                resolve_allowed_existing_path_with_roots(&coord_c, item_id.trim(), &allowed_roots)?;
            if is_protected_system_path(&src) {
                bail!("{}禁止重命名受保护的系统路径", ACCESS_DENIED_PREFIX);
            }
            let parent = src.parent().ok_or_else(|| anyhow!("无法获取父目录"))?;
            let raw_dst = parent.join(&new_name);
            let dst = resolve_allowed_target_path_with_roots(
                &coord_c,
                &raw_dst.to_string_lossy(),
                &allowed_roots,
            )?;
            if dst == src {
                return Ok(());
            }
            if std::fs::symlink_metadata(&dst).is_ok() {
                bail!("目标名称 '{}' 已存在", new_name);
            }
            std::fs::rename(&src, &dst)?;
            Ok(())
        })
        .await
        .map_err(|e| anyhow!("本地重命名任务异常: {}", e))?;
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let item_id_q = req.item_id.trim().to_string();
    let (drive, acc, is_dir, old_path) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db.get_node(&item_id_q)?;
            let is_dir = node.as_ref().map(|n| n.is_dir).unwrap_or(false);
            let old_path = db.resolve_node_path(&item_id_q).ok().flatten();
            Ok((drive, acc, is_dir, old_path))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "重命名云端文件").await?;
    let write_acc = &write_accts[0];

    coord
        .gdrive
        .rename_file(write_acc, req.item_id.trim(), &new_name)
        .await?;
    let item_id_w = req.item_id.trim().to_string();
    let new_name_w = new_name.clone();
    let new_path = coord
        .db
        .run_blocking_write(move |db| {
            db.update_node_name(&item_id_w, &new_name_w)?;
            Ok(db.resolve_node_path(&item_id_w).ok().flatten())
        })
        .await?;

    let mut hints = Vec::new();
    if let Some(op) = old_path {
        hints.push(RcloneRefreshHint {
            path: op,
            is_dir,
            is_deleted: true,
        });
    }
    if let Some(np) = new_path {
        hints.push(RcloneRefreshHint {
            path: np,
            is_dir,
            is_deleted: false,
        });
    }
    notify_rclone_paths(coord, hints).await;
    Ok(())
}

pub async fn preview_batch_rename(
    coord: &SyncCoordinator,
    req: &FmBatchRenamePreviewReq,
) -> Result<Vec<FmBatchRenamePreviewRow>> {
    let mut parent_ids: HashSet<String> = HashSet::new();
    for it in &req.items {
        parent_ids.insert(it.parent_id.clone());
    }

    let siblings_by_parent: HashMap<String, HashSet<String>> = if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let items_c = req.items.clone();
        tokio::task::spawn_blocking(move || -> Result<_> {
            let mut map: HashMap<String, HashSet<String>> = HashMap::new();
            for it in &items_c {
                if !it.id.trim().is_empty() {
                    let _ = resolve_allowed_existing_path_with_roots(
                        &coord_c,
                        it.id.trim(),
                        &allowed_roots,
                    )?;
                }
            }
            for pid in parent_ids {
                let p = resolve_allowed_existing_path_with_roots(&coord_c, &pid, &allowed_roots)?;
                let mut set = HashSet::new();
                if let Ok(rd) = std::fs::read_dir(&p) {
                    for ent in rd.flatten() {
                        set.insert(ent.file_name().to_string_lossy().to_string());
                    }
                }
                map.insert(pid, set);
            }
            Ok(map)
        })
        .await
        .map_err(|e| anyhow!("批量重命名预览任务异常: {}", e))??
    } else {
        let drive_id_q = req.drive_id.trim().to_string();
        coord
            .db
            .run_blocking(move |db| {
                let mut map: HashMap<String, HashSet<String>> = HashMap::new();
                for pid in parent_ids {
                    let mut set = HashSet::new();
                    if let Ok(children) = db.browse_children(&drive_id_q, &pid) {
                        for ch in children {
                            set.insert(ch.name);
                        }
                    }
                    map.insert(pid, set);
                }
                Ok(map)
            })
            .await?
    };

    compute_batch_rename_preview(&req.items, &req.rule, &siblings_by_parent)
}

pub async fn execute_batch_rename(
    coord: &SyncCoordinator,
    req: &FmBatchRenameExecuteReq,
) -> Result<FmOpResult> {
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    let active: Vec<&FmBatchRenamePreviewRow> = req
        .items
        .iter()
        .filter(|r| r.changed && r.conflict.is_none())
        .collect();
    if active.is_empty() {
        return Ok(out);
    }

    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let all_items = req.items.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmOpResult> {
            let active_owned: Vec<&FmBatchRenamePreviewRow> = all_items
                .iter()
                .filter(|r| r.changed && r.conflict.is_none())
                .collect();
            // Validate every item upfront before performing any filesystem mutation
            let mut validated: Vec<(PathBuf, PathBuf, PathBuf, String, String)> = Vec::new();
            for row in &all_items {
                let _ =
                    resolve_allowed_existing_path_with_roots(&coord_c, &row.id, &allowed_roots)?;
            }
            for row in &active_owned {
                let src =
                    resolve_allowed_existing_path_with_roots(&coord_c, &row.id, &allowed_roots)?;
                if is_protected_system_path(&src) {
                    bail!(
                        "{}禁止重命名受保护的系统路径 '{}'",
                        ACCESS_DENIED_PREFIX,
                        row.old_name
                    );
                }
                let parent = src.parent().ok_or_else(|| anyhow!("无法获取父目录"))?;
                let clean_new = validate_single_name(&row.new_name)?;
                let final_dst = resolve_allowed_target_path_with_roots(
                    &coord_c,
                    &parent.join(&clean_new).to_string_lossy(),
                    &allowed_roots,
                )?;
                let tmp = resolve_allowed_target_path_with_roots(
                    &coord_c,
                    &parent
                        .join(format!(
                            ".__sf_tmp_{}_{}",
                            uuid::Uuid::new_v4().simple(),
                            clean_new
                        ))
                        .to_string_lossy(),
                    &allowed_roots,
                )?;
                validated.push((src, tmp, final_dst, row.old_name.clone(), clean_new));
            }
            // Two-phase temp rename to safely handle cyclic shifts like E01 -> E02, E02 -> E03
            let mut staged: Vec<(PathBuf, PathBuf, PathBuf, String, String)> = Vec::new();
            for (src, tmp, final_dst, old_name, clean_new) in validated {
                match std::fs::rename(&src, &tmp) {
                    Ok(_) => staged.push((src, tmp, final_dst, old_name, clean_new)),
                    Err(e) => {
                        out.failed += 1;
                        out.errors
                            .push(format!("{} -> {}: {}", old_name, clean_new, e));
                    }
                }
            }
            for (src, tmp, final_dst, old_n, new_n) in staged {
                if std::fs::symlink_metadata(&final_dst).is_ok() {
                    out.failed += 1;
                    if std::fs::symlink_metadata(&src).is_err() {
                        if let Err(rb_err) = std::fs::rename(&tmp, &src) {
                            out.errors.push(format!(
                                "目标已存在，跳过 '{}'（回滚失败: {}）",
                                new_n, rb_err
                            ));
                        } else {
                            out.errors.push(format!("目标已存在，已回滚 '{}'", old_n));
                        }
                    } else {
                        out.errors.push(format!("目标已存在，跳过 '{}'", new_n));
                    }
                    continue;
                }
                match std::fs::rename(&tmp, &final_dst) {
                    Ok(_) => {
                        out.succeeded += 1;
                        out.messages.push(format!("{} -> {}", old_n, new_n));
                    }
                    Err(e) => {
                        out.failed += 1;
                        if std::fs::symlink_metadata(&src).is_err() {
                            if let Err(rb_err) = std::fs::rename(&tmp, &src) {
                                out.errors.push(format!(
                                    "{} -> {}: {}（回滚失败: {}）",
                                    old_n, new_n, e, rb_err
                                ));
                            } else {
                                out.errors.push(format!(
                                    "{} -> {}: {}（已回滚至 '{}'）",
                                    old_n, new_n, e, old_n
                                ));
                            }
                        } else {
                            out.errors.push(format!("{} -> {}: {}", old_n, new_n, e));
                        }
                    }
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| anyhow!("本地批量重命名任务异常: {}", e))?;
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let (drive, acc) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            Ok((drive, acc))
        })
        .await?;
    let (write_pool, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "批量重命名云端文件").await?;
    let streams =
        crate::gdrive::auto_cloud_write_streams(write_pool.len(), 0).min(active.len().max(1));
    let sem = Arc::new(Semaphore::new(streams));
    let write_pool = Arc::new(write_pool);

    let mut valid_rows = Vec::new();
    for (idx, row) in active.iter().enumerate() {
        let Ok(clean_new) = validate_single_name(&row.new_name) else {
            out.failed += 1;
            out.errors.push(format!("非法文件名 '{}'", row.new_name));
            continue;
        };
        valid_rows.push((idx, row.id.clone(), row.old_name.clone(), clean_new));
    }
    let prepared = coord
        .db
        .run_blocking(move |db| {
            let mut prepared = Vec::with_capacity(valid_rows.len());
            for (idx, id, old_name, clean_new) in valid_rows {
                let is_dir = db
                    .get_node(&id)
                    .ok()
                    .flatten()
                    .map(|n| n.is_dir)
                    .unwrap_or(false);
                let old_p = db.resolve_node_path(&id).ok().flatten();
                prepared.push((idx, id, old_name, clean_new, is_dir, old_p));
            }
            Ok(prepared)
        })
        .await?;

    let mut handles = Vec::with_capacity(prepared.len());
    for (idx, id, old_name, clean_new, is_dir, old_p) in prepared {
        let permit = sem.clone().acquire_owned().await?;
        let gdrive = coord.gdrive.clone();
        let db = coord.db.clone();
        let w_acc = write_pool[idx % write_pool.len()].clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            match gdrive.rename_file(&w_acc, &id, &clean_new).await {
                Ok(_) => {
                    let id_w = id.clone();
                    let name_w = clean_new.clone();
                    let new_p = db
                        .run_blocking_write(move |db| {
                            let _ = db.update_node_name(&id_w, &name_w);
                            Ok(db.resolve_node_path(&id_w).ok().flatten())
                        })
                        .await
                        .ok()
                        .flatten();
                    Ok((old_name, clean_new, is_dir, old_p, new_p))
                }
                Err(e) => Err(format!("{} -> {}: {}", old_name, clean_new, e)),
            }
        }));
    }

    let mut hints = Vec::new();
    for h in handles {
        match h.await {
            Ok(Ok((old_name, clean_new, is_dir, old_p, new_p))) => {
                if let Some(op) = old_p {
                    hints.push(RcloneRefreshHint {
                        path: op,
                        is_dir,
                        is_deleted: true,
                    });
                }
                if let Some(np) = new_p {
                    hints.push(RcloneRefreshHint {
                        path: np,
                        is_dir,
                        is_deleted: false,
                    });
                }
                out.succeeded += 1;
                out.messages.push(format!("{} -> {}", old_name, clean_new));
            }
            Ok(Err(e)) => {
                out.failed += 1;
                out.errors.push(e);
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!("重命名任务异常: {}", e));
            }
        }
    }
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}

pub async fn delete_items(coord: &SyncCoordinator, req: &FmDeleteReq) -> Result<FmOpResult> {
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_ids = req.item_ids.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmOpResult> {
            // Validate every target upfront before deleting anything
            let mut to_delete: Vec<(String, PathBuf, bool)> = Vec::new();
            for raw in &item_ids {
                let trimmed = raw.trim();
                if trimmed.is_empty() {
                    bail!("{}删除路径不能为空", ACCESS_DENIED_PREFIX);
                }
                let raw_path = Path::new(trimmed);
                match std::fs::symlink_metadata(raw_path) {
                    Ok(meta) => {
                        if meta.file_type().is_symlink() {
                            // Reject symlinks that resolve outside allowed roots or are dangling
                            let _ = resolve_allowed_existing_path_with_roots(
                                &coord_c,
                                trimmed,
                                &allowed_roots,
                            )?;
                            let parent = raw_path.parent().ok_or_else(|| {
                                anyhow!("{}无法解析符号链接父目录", ACCESS_DENIED_PREFIX)
                            })?;
                            let canon_parent = resolve_allowed_existing_path_with_roots(
                                &coord_c,
                                &parent.to_string_lossy(),
                                &allowed_roots,
                            )?;
                            let fname = raw_path.file_name().ok_or_else(|| {
                                anyhow!("{}非法符号链接名称", ACCESS_DENIED_PREFIX)
                            })?;
                            let link_path = canon_parent.join(fname);
                            to_delete.push((raw.clone(), link_path, false));
                        } else {
                            let canon = resolve_allowed_existing_path_with_roots(
                                &coord_c,
                                trimmed,
                                &allowed_roots,
                            )?;
                            if is_protected_system_path(&canon) {
                                bail!("{}拒绝删除受保护的系统目录 '{}'", ACCESS_DENIED_PREFIX, raw);
                            }
                            let is_dir = meta.is_dir();
                            if is_dir {
                                ensure_tree_has_no_escaping_symlinks(
                                    &coord_c,
                                    &canon,
                                    &allowed_roots,
                                )?;
                            }
                            to_delete.push((raw.clone(), canon, is_dir));
                        }
                    }
                    Err(_) => {
                        // Reject non-existent paths outside allowed roots
                        let _ = resolve_allowed_target_path_with_roots(
                            &coord_c,
                            trimmed,
                            &allowed_roots,
                        )?;
                    }
                }
            }
            for (raw, p, is_dir) in to_delete {
                let res = if is_dir {
                    std::fs::remove_dir_all(&p)
                } else {
                    std::fs::remove_file(&p)
                };
                match res {
                    Ok(_) => {
                        out.succeeded += 1;
                        out.messages.push(format!("已删除 {}", raw));
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("删除 '{}' 失败: {}", raw, e));
                    }
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| anyhow!("本地删除任务异常: {}", e))?;
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let item_ids_q = req.item_ids.clone();
    let (drive, acc, item_meta) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let mut item_meta = Vec::with_capacity(item_ids_q.len());
            for id in item_ids_q {
                let node = db.get_node(&id)?;
                let is_dir = node.as_ref().map(|n| n.is_dir).unwrap_or(false);
                let old_p = db.resolve_node_path(&id).ok().flatten();
                item_meta.push((id, is_dir, old_p));
            }
            Ok((drive, acc, item_meta))
        })
        .await?;
    let (write_pool, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, true, "删除云端文件").await?;
    let streams =
        crate::gdrive::auto_cloud_write_streams(write_pool.len(), 0).min(item_meta.len().max(1));
    let sem = Arc::new(Semaphore::new(streams));
    let write_pool = Arc::new(write_pool);

    let mut handles = Vec::with_capacity(item_meta.len());
    for (idx, (id_owned, is_dir, old_p)) in item_meta.into_iter().enumerate() {
        let permit = sem.clone().acquire_owned().await?;
        let gdrive = coord.gdrive.clone();
        let db = coord.db.clone();
        let w_acc = write_pool[idx % write_pool.len()].clone();
        handles.push(tokio::spawn(async move {
            let _permit = permit;
            match gdrive.trash_file(&w_acc, &id_owned).await {
                Ok(_) => {
                    if is_dir {
                        let _ = db.delete_node_subtree(&id_owned).await;
                    } else {
                        let _ = db.delete_single_node(&id_owned).await;
                    }
                    Ok((id_owned, is_dir, old_p))
                }
                Err(e) => Err(format!("回收 '{}' 失败: {}", id_owned, e)),
            }
        }));
    }

    let mut hints = Vec::new();
    for h in handles {
        match h.await {
            Ok(Ok((id, is_dir, old_p))) => {
                if let Some(op) = old_p {
                    hints.push(RcloneRefreshHint {
                        path: op.clone(),
                        is_dir,
                        is_deleted: true,
                    });
                    out.messages.push(format!("已移入回收站 {}", op));
                } else {
                    out.messages.push(format!("已移入回收站 {}", id));
                }
                out.succeeded += 1;
            }
            Ok(Err(e)) => {
                out.failed += 1;
                out.errors.push(e);
            }
            Err(e) => {
                out.failed += 1;
                out.errors.push(format!("回收任务异常: {}", e));
            }
        }
    }
    let _ = coord.db.refresh_drive_node_count(&drive.drive_id).await;
    notify_rclone_paths(coord, hints).await;
    Ok(out)
}

fn copy_local_recursive(
    coord: &SyncCoordinator,
    src: &Path,
    dst: &Path,
    allowed_roots: &[PathBuf],
) -> Result<()> {
    let _ = check_symlink_confined(coord, src, allowed_roots)?;
    let canon_src = canonicalize_clean(src)?;
    if !is_path_within_allowed_roots(coord, &canon_src, allowed_roots) {
        bail!(
            "{}源路径 '{}' 不在允许的本地根目录范围内",
            ACCESS_DENIED_PREFIX,
            src.display()
        );
    }
    let resolved_dst =
        resolve_allowed_target_path_with_roots(coord, &dst.to_string_lossy(), allowed_roots)?;
    if canon_src.is_dir() {
        // Guard against copying folder into itself
        if resolved_dst.starts_with(&canon_src) {
            bail!("不能将文件夹复制到自身子目录内");
        }
        std::fs::create_dir_all(&resolved_dst)?;
        for entry in std::fs::read_dir(&canon_src)? {
            let entry = entry?;
            let child_src = entry.path();
            let _ = check_symlink_confined(coord, &child_src, allowed_roots)?;
            let child_dst = resolved_dst.join(entry.file_name());
            copy_local_recursive(coord, &child_src, &child_dst, allowed_roots)?;
        }
    } else {
        if std::fs::symlink_metadata(&resolved_dst).is_ok() {
            bail!(
                "目标路径 '{}' 已存在，拒绝覆盖",
                path_to_display_slash(&resolved_dst)
            );
        }
        if let Some(p) = resolved_dst.parent() {
            std::fs::create_dir_all(p)?;
        }
        std::fs::copy(&canon_src, &resolved_dst)?;
    }
    Ok(())
}

pub async fn transfer_items(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
) -> Result<FmOpResult> {
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };

    // Case 1: Local -> Local
    if req.src_medium == "local" && req.dst_medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let dst_path = req.dst_path.clone();
        let item_ids = req.item_ids.clone();
        return tokio::task::spawn_blocking(move || -> Result<FmOpResult> {
            let dst_dir = resolve_allowed_existing_path_with_roots(
                &coord_c,
                dst_path.trim(),
                &allowed_roots,
            )?;
            if !dst_dir.is_dir() {
                bail!("目标本地目录 '{}' 不是目录", dst_path);
            }
            // Upfront validate every source and target path before mutating anything
            let mut plan: Vec<(String, PathBuf, PathBuf, OsString)> = Vec::new();
            for raw in &item_ids {
                let src =
                    resolve_allowed_existing_path_with_roots(&coord_c, raw.trim(), &allowed_roots)?;
                if is_move && is_protected_system_path(&src) {
                    bail!("{}禁止移动受保护目录 '{}'", ACCESS_DENIED_PREFIX, raw);
                }
                if src.is_dir() {
                    ensure_tree_has_no_escaping_symlinks(&coord_c, &src, &allowed_roots)?;
                }
                let fname = src
                    .file_name()
                    .ok_or_else(|| anyhow!("{}非法源路径 '{}'", ACCESS_DENIED_PREFIX, raw))?
                    .to_os_string();
                let dst = resolve_allowed_target_path_with_roots(
                    &coord_c,
                    &dst_dir.join(&fname).to_string_lossy(),
                    &allowed_roots,
                )?;
                plan.push((raw.clone(), src, dst, fname));
            }

            for (raw, src, dst, fname) in plan {
                if dst == src {
                    continue;
                }
                if std::fs::symlink_metadata(&dst).is_ok() {
                    out.failed += 1;
                    out.errors.push(format!(
                        "目标 '{}' 已存在，拒绝覆盖",
                        fname.to_string_lossy()
                    ));
                    continue;
                }
                let src_is_dir = std::fs::symlink_metadata(&src)
                    .map(|m| m.is_dir())
                    .unwrap_or(false);
                if is_move {
                    if src_is_dir && dst.starts_with(&src) {
                        out.failed += 1;
                        out.errors
                            .push(format!("不能将 '{}' 移动到自身子目录", raw));
                        continue;
                    }
                    let res = match std::fs::rename(&src, &dst) {
                        Ok(_) => Ok(()),
                        Err(_) => {
                            // Cross-filesystem move fallback: copy + remove
                            copy_local_recursive(&coord_c, &src, &dst, &allowed_roots).and_then(
                                |_| {
                                    if src_is_dir {
                                        std::fs::remove_dir_all(&src)?;
                                    } else {
                                        std::fs::remove_file(&src)?;
                                    }
                                    Ok(())
                                },
                            )
                        }
                    };
                    match res {
                        Ok(_) => {
                            out.succeeded += 1;
                            out.messages
                                .push(format!("已移动 {}", fname.to_string_lossy()));
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("移动 '{}' 失败: {}", raw, e));
                        }
                    }
                } else {
                    match copy_local_recursive(&coord_c, &src, &dst, &allowed_roots) {
                        Ok(_) => {
                            out.succeeded += 1;
                            out.messages
                                .push(format!("已复制 {}", fname.to_string_lossy()));
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("复制 '{}' 失败: {}", raw, e));
                        }
                    }
                }
            }
            Ok(out)
        })
        .await
        .map_err(|e| anyhow!("本地传输任务异常: {}", e))?;
    }

    // Case 2: GDrive -> GDrive (Move or Copy)
    if req.src_medium == "gdrive" && req.dst_medium == "gdrive" {
        let src_drive_id = req.src_drive_id.trim();
        let dst_drive_id = req.dst_drive_id.trim();
        let mutates_source = is_move || req.delete_source;
        if mutates_source && src_drive_id.is_empty() {
            bail!(
                "{}移动或删除源云端文件时必须指定源网盘",
                ACCESS_DENIED_PREFIX
            );
        }
        let dst_drive_id_q = dst_drive_id.to_string();
        let src_drive_id_q = src_drive_id.to_string();
        let (dst_drive, dst_acc, src_pair) = coord
            .db
            .run_blocking(move |db| {
                let dst_drive = db
                    .get_drive(&dst_drive_id_q)?
                    .ok_or_else(|| anyhow!("目标网盘不存在"))?;
                let dst_acc = db
                    .get_account(&dst_drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到目标网盘账号"))?;
                let same_drive = !src_drive_id_q.is_empty() && src_drive_id_q == dst_drive.drive_id;
                let src_pair = if mutates_source && !same_drive {
                    let src_drive = db
                        .get_drive(&src_drive_id_q)?
                        .ok_or_else(|| anyhow!("源网盘不存在"))?;
                    let src_acc = db
                        .get_account(&src_drive.account_id)?
                        .ok_or_else(|| anyhow!("未找到源网盘账号"))?;
                    Some((src_drive, src_acc))
                } else {
                    None
                };
                Ok((dst_drive, dst_acc, src_pair))
            })
            .await?;
        let same_drive = !src_drive_id.is_empty() && src_drive_id == dst_drive.drive_id;
        let dst_require_trash_move = mutates_source && same_drive;
        let (dst_write_accts, _, _, _) = resolve_drive_writable_pool_or_err(
            coord,
            &dst_drive,
            &dst_acc,
            dst_require_trash_move,
            if is_move {
                "移动云端文件"
            } else {
                "复制云端文件"
            },
        )
        .await?;
        let dst_write_acc = dst_write_accts[0].clone();
        let src_trash_acc = if mutates_source {
            if same_drive {
                Some(dst_write_acc.clone())
            } else {
                let (src_drive, src_acc) = src_pair.ok_or_else(|| anyhow!("源网盘不存在"))?;
                let (src_write_accts, _, _, _) = resolve_drive_writable_pool_or_err(
                    coord,
                    &src_drive,
                    &src_acc,
                    true,
                    "删除源云端文件",
                )
                .await?;
                Some(src_write_accts[0].clone())
            }
        } else {
            None
        };
        let dst_fid = if req.dst_folder_id.trim().is_empty() {
            dst_drive.drive_id.clone()
        } else {
            req.dst_folder_id.trim().to_string()
        };

        // Upfront verify every existing source node belongs to the authorized source drive
        // so an empty or spoofed src_drive_id cannot bypass another drive's read_only_lock.
        if !src_drive_id.is_empty() {
            let item_ids_check = req.item_ids.clone();
            let src_drive_id_check = src_drive_id.to_string();
            coord
                .db
                .run_blocking(move |db| {
                    for id in &item_ids_check {
                        if let Some(node) = db.get_node(id)? {
                            if node.drive_id != src_drive_id_check {
                                bail!(
                                    "{}源云端节点 '{}' 属于网盘 '{}'，与请求源网盘 '{}' 不匹配",
                                    ACCESS_DENIED_PREFIX,
                                    node.id,
                                    node.drive_id,
                                    src_drive_id_check
                                );
                            }
                        }
                    }
                    Ok(())
                })
                .await?;
        }
        let mut hints = Vec::new();

        for id in &req.item_ids {
            let Some(node) = coord.db.get_node(id).await? else {
                out.failed += 1;
                out.errors.push(format!("未找到云端节点 {}", id));
                continue;
            };
            if is_move && same_drive {
                if node.parent_id == dst_fid || node.id == dst_fid {
                    continue;
                }
                let old_p = coord.db.resolve_node_path(&node.id).await.ok().flatten();
                match coord
                    .gdrive
                    .move_file_parent(&dst_write_acc, &node.id, &node.parent_id, &dst_fid)
                    .await
                {
                    Ok(_) => {
                        let nid_w = node.id.clone();
                        let dfid_w = dst_fid.clone();
                        let new_p = coord
                            .db
                            .run_blocking_write(move |db| {
                                let _ = db.update_node_parent(&nid_w, &dfid_w);
                                Ok(db.resolve_node_path(&nid_w).ok().flatten())
                            })
                            .await
                            .ok()
                            .flatten();
                        if let Some(op) = old_p {
                            hints.push(RcloneRefreshHint {
                                path: op,
                                is_dir: node.is_dir,
                                is_deleted: true,
                            });
                        }
                        if let Some(np) = new_p {
                            hints.push(RcloneRefreshHint {
                                path: np,
                                is_dir: node.is_dir,
                                is_deleted: false,
                            });
                        }
                        out.succeeded += 1;
                        out.messages.push(format!("已移动 {}", node.name));
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("移动 '{}' 失败: {}", node.name, e));
                    }
                }
            } else {
                // Copy (same drive or cross-drive)
                if node.is_dir {
                    // Recursive folder copy using SQLite subtree
                    match copy_cloud_folder_recursive(coord, &dst_drive, &dst_acc, &node, &dst_fid)
                        .await
                    {
                        Ok((copied_cnt, new_root)) => {
                            if let Ok(Some(np)) = coord.db.resolve_node_path(&new_root.id).await {
                                hints.push(RcloneRefreshHint {
                                    path: np,
                                    is_dir: true,
                                    is_deleted: false,
                                });
                            }
                            out.succeeded += 1;
                            out.messages
                                .push(format!("已复制目录 {} ({} 项)", node.name, copied_cnt));
                            if let Some(ref trash_acc) = src_trash_acc {
                                let _ = coord.gdrive.trash_file(trash_acc, &node.id).await;
                                let _ = coord.db.delete_node_subtree(&node.id).await;
                            }
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors
                                .push(format!("复制目录 '{}' 失败: {}", node.name, e));
                        }
                    }
                } else {
                    match coord
                        .gdrive
                        .copy_file(
                            &dst_write_acc,
                            &dst_drive.drive_id,
                            &node.id,
                            &dst_fid,
                            Some(&node.name),
                        )
                        .await
                    {
                        Ok(copied) => {
                            let copied_for_db = copied.clone();
                            let np_opt = coord
                                .db
                                .run_blocking_write(move |db| {
                                    let _ = db.upsert_node(&copied_for_db);
                                    Ok(db.resolve_node_path(&copied_for_db.id).ok().flatten())
                                })
                                .await
                                .ok()
                                .flatten();
                            if let Some(np) = np_opt {
                                hints.push(RcloneRefreshHint {
                                    path: np,
                                    is_dir: false,
                                    is_deleted: false,
                                });
                            }
                            if let Some(ref trash_acc) = src_trash_acc {
                                let _ = coord.gdrive.trash_file(trash_acc, &node.id).await;
                                let _ = coord.db.delete_single_node(&node.id).await;
                            }
                            out.succeeded += 1;
                            out.messages.push(format!("已复制 {}", node.name));
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("复制 '{}' 失败: {}", node.name, e));
                        }
                    }
                }
            }
        }
        let _ = coord.db.refresh_drive_node_count(&dst_drive.drive_id).await;
        notify_rclone_paths(coord, hints).await;
        return Ok(out);
    }

    // Case 3: GDrive -> Local (Stream-concurrent Download via Drive read carrier)
    if req.src_medium == "gdrive" && req.dst_medium == "local" {
        let src_drive_id_q = req.src_drive_id.trim().to_string();
        let item_ids_q = req.item_ids.clone();
        let (src_drive, src_acc, fetched_items, missing_count) = coord
            .db
            .run_blocking(move |db| {
                let src_drive = db
                    .get_drive(&src_drive_id_q)?
                    .ok_or_else(|| anyhow!("源网盘不存在"))?;
                let src_acc = db
                    .get_account(&src_drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到源网盘账号"))?;
                let mut fetched = Vec::with_capacity(item_ids_q.len());
                let mut missing = 0usize;
                for id in &item_ids_q {
                    let Some(node) = db.get_node(id)? else {
                        missing += 1;
                        continue;
                    };
                    let sub = if node.is_dir {
                        db.list_subtree_files_with_rel_path(&src_drive.drive_id, &node.id)?
                    } else {
                        Vec::new()
                    };
                    fetched.push((node, sub));
                }
                Ok((src_drive, src_acc, fetched, missing))
            })
            .await?;

        let (read_accts, _, _, _, _) = coord.resolve_drive_read_pool(&src_drive, &src_acc).await;
        let read_n = read_accts.len().max(1);
        let read_p = crate::gdrive::count_distinct_projects(&read_accts);
        let base_dl_streams = crate::gdrive::auto_meta_download_streams(read_n, read_p, 0);

        struct PendingFmDownload {
            file_id: String,
            name: String,
            size: i64,
            target: PathBuf,
            dir_idx: Option<usize>,
        }

        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_plan = coord.clone();
        let dst_path_raw = req.dst_path.clone();
        let (mut dir_summaries, jobs, plan_failed, plan_errors) =
            tokio::task::spawn_blocking(move || -> Result<_> {
                let dst_dir = resolve_allowed_target_path_with_roots(
                    &coord_plan,
                    dst_path_raw.trim(),
                    &allowed_roots,
                )?;
                std::fs::create_dir_all(&dst_dir)?;

                let mut dir_summaries: Vec<(String, usize)> = Vec::new();
                let mut jobs: Vec<PendingFmDownload> = Vec::new();
                let mut plan_failed = missing_count;
                let mut plan_errors: Vec<String> = Vec::new();

                for (node, sub) in fetched_items {
                    if node.is_dir {
                        let folder_seg = Database::sanitize_drive_segment(&node.name);
                        let folder_dst =
                            match safe_join_under_root(&dst_dir, &folder_seg).and_then(|p| {
                                resolve_allowed_target_path_with_roots(
                                    &coord_plan,
                                    &p.to_string_lossy(),
                                    &allowed_roots,
                                )
                            }) {
                                Ok(p) => p,
                                Err(e) => {
                                    tracing::warn!(
                                        node_id = %node.id,
                                        name = %node.name,
                                        error = %e,
                                        "Skipping unsafe folder path during transfer_items"
                                    );
                                    plan_failed += 1;
                                    plan_errors
                                        .push(format!("跳过不安全目录路径 '{}': {}", node.name, e));
                                    continue;
                                }
                            };
                        std::fs::create_dir_all(&folder_dst)?;
                        let d_idx = dir_summaries.len();
                        dir_summaries.push((node.name.clone(), 0));
                        let mut added = 0usize;
                        for (child, rel) in sub {
                            if child.is_dir {
                                continue;
                            }
                            if added >= 200 {
                                plan_errors.push("单次目录下载上限 200 个文件，已截断".into());
                                break;
                            }
                            let target =
                                match safe_join_under_root(&folder_dst, &rel).and_then(|p| {
                                    resolve_allowed_target_path_with_roots(
                                        &coord_plan,
                                        &p.to_string_lossy(),
                                        &allowed_roots,
                                    )
                                }) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        tracing::warn!(
                                            node_id = %child.id,
                                            rel = %rel,
                                            error = %e,
                                            "Skipping unsafe child path during transfer_items"
                                        );
                                        plan_failed += 1;
                                        plan_errors
                                            .push(format!("跳过不安全文件路径 '{}': {}", rel, e));
                                        continue;
                                    }
                                };
                            if let Some(p) = target.parent() {
                                let _ = std::fs::create_dir_all(p);
                            }
                            jobs.push(PendingFmDownload {
                                file_id: child.id,
                                name: child.name,
                                size: child.size,
                                target,
                                dir_idx: Some(d_idx),
                            });
                            added += 1;
                        }
                    } else {
                        let file_seg = Database::sanitize_drive_segment(&node.name);
                        let target = match safe_join_under_root(&dst_dir, &file_seg).and_then(|p| {
                            resolve_allowed_target_path_with_roots(
                                &coord_plan,
                                &p.to_string_lossy(),
                                &allowed_roots,
                            )
                        }) {
                            Ok(p) => p,
                            Err(e) => {
                                tracing::warn!(
                                    node_id = %node.id,
                                    name = %node.name,
                                    error = %e,
                                    "Skipping unsafe file path during transfer_items"
                                );
                                plan_failed += 1;
                                plan_errors
                                    .push(format!("跳过不安全文件路径 '{}': {}", node.name, e));
                                continue;
                            }
                        };
                        jobs.push(PendingFmDownload {
                            file_id: node.id,
                            name: node.name,
                            size: node.size,
                            target,
                            dir_idx: None,
                        });
                    }
                }
                Ok((dir_summaries, jobs, plan_failed, plan_errors))
            })
            .await
            .map_err(|e| anyhow!("下载目标准备任务异常: {}", e))??;

        out.failed += plan_failed;
        out.errors.extend(plan_errors);

        if !jobs.is_empty() {
            // Keep large-file batches (any file > 20 MB) gentle at <= 4 streams to avoid bandwidth saturation
            let has_large = jobs.iter().any(|j| j.size > 20 * 1024 * 1024);
            let eff_streams = if has_large {
                base_dl_streams.min(4)
            } else {
                base_dl_streams
            }
            .min(jobs.len())
            .max(1);
            let sem = Arc::new(Semaphore::new(eff_streams));
            let mut handles = Vec::with_capacity(jobs.len());
            for job in jobs {
                let permit = sem.clone().acquire_owned().await?;
                let coord_c = coord.clone();
                let drv_c = src_drive.clone();
                let acc_c = src_acc.clone();
                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    match coord_c
                        .download_cloud_file_to_path(&drv_c, &acc_c, &job.file_id, &job.target)
                        .await
                    {
                        Ok(_) => Ok((job.name, job.dir_idx)),
                        Err(e) => Err((job.name, job.dir_idx, e.to_string())),
                    }
                }));
            }
            for h in handles {
                match h.await {
                    Ok(Ok((name, Some(d_idx)))) => {
                        if let Some(entry) = dir_summaries.get_mut(d_idx) {
                            entry.1 += 1;
                        }
                        let _ = name;
                    }
                    Ok(Ok((name, None))) => {
                        out.succeeded += 1;
                        out.messages.push(format!("已下载 {}", name));
                    }
                    Ok(Err((name, Some(_), err))) => {
                        out.errors.push(format!("下载 '{}' 失败: {}", name, err));
                    }
                    Ok(Err((name, None, err))) => {
                        out.failed += 1;
                        out.errors.push(format!("下载 '{}' 失败: {}", name, err));
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("下载任务异常: {}", e));
                    }
                }
            }
        }
        for (dname, cnt) in dir_summaries {
            out.succeeded += 1;
            out.messages
                .push(format!("已下载目录 {} ({} 文件)", dname, cnt));
        }
        return Ok(out);
    }

    // Case 4: Local -> GDrive (Stream-concurrent Resumable Upload via writable carrier)
    if req.src_medium == "local" && req.dst_medium == "gdrive" {
        let dst_drive_id_q = req.dst_drive_id.trim().to_string();
        let (dst_drive, dst_acc) = coord
            .db
            .run_blocking(move |db| {
                let dst_drive = db
                    .get_drive(&dst_drive_id_q)?
                    .ok_or_else(|| anyhow!("目标网盘不存在"))?;
                let dst_acc = db
                    .get_account(&dst_drive.account_id)?
                    .ok_or_else(|| anyhow!("未找到目标网盘账号"))?;
                Ok((dst_drive, dst_acc))
            })
            .await?;
        let (w_accts, w_pkey, w_strat, w_cd) =
            resolve_drive_writable_pool_or_err(coord, &dst_drive, &dst_acc, false, "上传文件")
                .await?;
        let dst_fid = if req.dst_folder_id.trim().is_empty() {
            dst_drive.drive_id.clone()
        } else {
            req.dst_folder_id.trim().to_string()
        };
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_plan = coord.clone();
        let item_ids = req.item_ids.clone();
        let (upload_jobs, plan_failed, plan_errors) =
            tokio::task::spawn_blocking(move || -> Result<_> {
                let mut upload_jobs: Vec<(PathBuf, String)> = Vec::new();
                let mut plan_failed = 0usize;
                let mut plan_errors: Vec<String> = Vec::new();
                for raw in &item_ids {
                    let src = resolve_allowed_existing_path_with_roots(
                        &coord_plan,
                        raw.trim(),
                        &allowed_roots,
                    )?;
                    if src.is_dir() {
                        plan_failed += 1;
                        plan_errors.push(format!(
                            "暂仅支持上传单个或多个文件（跳过目录 '{}'）",
                            src.display()
                        ));
                        continue;
                    }
                    let fname = src
                        .file_name()
                        .map(|n| n.to_string_lossy().to_string())
                        .unwrap_or_else(|| "file".into());
                    upload_jobs.push((src, fname));
                }
                Ok((upload_jobs, plan_failed, plan_errors))
            })
            .await
            .map_err(|e| anyhow!("上传路径校验任务异常: {}", e))??;

        out.failed += plan_failed;
        out.errors.extend(plan_errors);

        let mut hints = Vec::new();
        if !upload_jobs.is_empty() {
            let eff_streams = crate::gdrive::auto_cloud_write_streams(w_accts.len(), 0)
                .min(upload_jobs.len())
                .max(1);
            let sem = Arc::new(Semaphore::new(eff_streams));
            let w_accts = Arc::new(w_accts);
            let mut handles = Vec::with_capacity(upload_jobs.len());
            for (src, fname) in upload_jobs {
                let permit = sem.clone().acquire_owned().await?;
                let hub = coord.gdrive.clone();
                let db = coord.db.clone();
                let accts = w_accts.clone();
                let pkey = w_pkey.clone();
                let did = dst_drive.drive_id.clone();
                let pfid = dst_fid.clone();
                handles.push(tokio::spawn(async move {
                    let _permit = permit;
                    match hub
                        .upload_file_resumable_pooled(
                            &accts, &pkey, w_strat, w_cd, &did, &pfid, None, &fname, &src,
                        )
                        .await
                    {
                        Ok(uploaded) => {
                            let np = db
                                .run_blocking_write(move |db| {
                                    let _ =
                                        db.record_self_upload(&uploaded.id, &uploaded.md5_checksum);
                                    let _ = db.upsert_node(&uploaded);
                                    Ok(db.resolve_node_path(&uploaded.id).ok().flatten())
                                })
                                .await
                                .ok()
                                .flatten();
                            if is_move {
                                let _ = tokio::fs::remove_file(&src).await;
                            }
                            Ok((fname, np))
                        }
                        Err(e) => Err(format!("上传 '{}' 失败: {}", fname, e)),
                    }
                }));
            }
            for h in handles {
                match h.await {
                    Ok(Ok((fname, np))) => {
                        if let Some(p) = np {
                            hints.push(RcloneRefreshHint {
                                path: p,
                                is_dir: false,
                                is_deleted: false,
                            });
                        }
                        out.succeeded += 1;
                        out.messages.push(format!("已上传 {}", fname));
                    }
                    Ok(Err(e)) => {
                        out.failed += 1;
                        out.errors.push(e);
                    }
                    Err(e) => {
                        out.failed += 1;
                        out.errors.push(format!("上传任务异常: {}", e));
                    }
                }
            }
        }
        let _ = coord.db.refresh_drive_node_count(&dst_drive.drive_id).await;
        notify_rclone_paths(coord, hints).await;
        return Ok(out);
    }

    bail!("不支持的跨介质传输组合")
}

async fn copy_cloud_folder_recursive(
    coord: &SyncCoordinator,
    dst_drive: &DriveRecord,
    dst_acc: &GoogleAccount,
    src_folder: &CloudNode,
    dst_parent_id: &str,
) -> Result<(usize, CloudNode)> {
    use futures::stream::{self, StreamExt};

    let (w_accts, w_pkey, w_strat, w_cd) = coord
        .resolve_drive_write_pool(dst_drive, dst_acc, None, false)
        .await;
    if w_accts.is_empty() {
        bail!("目标网盘无可用可写账号（主账号已开启只读保护且号池无可用可写账号），无法复制目录");
    }
    let dst_drive_id = dst_drive.drive_id.as_str();

    let sub = coord
        .db
        .list_subtree_files_with_rel_path(&src_folder.drive_id, &src_folder.id)
        .await?;
    let mut dirs: Vec<CloudNode> = Vec::new();
    let mut files: Vec<CloudNode> = Vec::new();
    for (n, _) in sub {
        if n.is_dir {
            dirs.push(n);
        } else {
            files.push(n);
        }
    }

    // For cross-drive copies, filter file-copy candidates by cached source-drive read roles
    // (allowing unprobed accounts or transient probe errors, blocking definitive !can_read roles).
    let file_copy_accts: Vec<GoogleAccount> = if src_folder.drive_id != dst_drive.drive_id {
        let src_role_map = coord
            .db
            .list_account_drive_roles_for_drive(&src_folder.drive_id)
            .await
            .unwrap_or_default();
        w_accts
            .iter()
            .filter(|acc| match src_role_map.get(&acc.id) {
                Some(r) if r.role != "error" => r.can_read,
                _ => true,
            })
            .cloned()
            .collect()
    } else {
        w_accts.clone()
    };

    if !files.is_empty() && file_copy_accts.is_empty() {
        bail!(
            "目标网盘写号池中无可用账号具备源网盘 ({}) 读取权限，无法跨盘复制文件",
            src_folder.drive_id
        );
    }

    let max_streams = crate::gdrive::auto_cloud_write_streams(w_accts.len(), 0).max(1);

    let new_root = coord
        .gdrive
        .create_folder_pooled(
            &w_accts,
            &w_pkey,
            w_strat,
            w_cd,
            dst_drive_id,
            dst_parent_id,
            &src_folder.name,
        )
        .await?;
    coord.db.upsert_node(&new_root).await?;

    let mut id_map: HashMap<String, String> = HashMap::new();
    id_map.insert(src_folder.id.clone(), new_root.id.clone());

    let mut copied = 1usize;
    // Create dirs top-down, parallelizing sibling folders within each level while preserving
    // parent-before-child ordering and safely updating SQLite + id_map on the driver task.
    let mut remaining_dirs = dirs;
    for _ in 0..32 {
        if remaining_dirs.is_empty() {
            break;
        }
        let mut ready: Vec<(CloudNode, String)> = Vec::new();
        let mut next_round: Vec<CloudNode> = Vec::new();
        for d in remaining_dirs {
            if let Some(mapped_parent) = id_map.get(&d.parent_id).cloned() {
                ready.push((d, mapped_parent));
            } else {
                next_round.push(d);
            }
        }
        remaining_dirs = next_round;
        if ready.is_empty() {
            break;
        }

        let level_concurrency = max_streams.min(ready.len()).max(1);
        let w_accts_ref = &w_accts;
        let w_pkey_ref = w_pkey.as_str();
        let mut level_stream = stream::iter(ready)
            .map(|(d, mapped_parent)| async move {
                let created = coord
                    .gdrive
                    .create_folder_pooled(
                        w_accts_ref,
                        w_pkey_ref,
                        w_strat,
                        w_cd,
                        dst_drive_id,
                        &mapped_parent,
                        &d.name,
                    )
                    .await?;
                Ok::<(String, CloudNode), anyhow::Error>((d.id, created))
            })
            .buffer_unordered(level_concurrency);

        let mut first_err: Option<anyhow::Error> = None;
        while let Some(res) = level_stream.next().await {
            match res {
                Ok((src_id, created)) => {
                    if let Err(e) = coord.db.upsert_node(&created).await {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    } else {
                        id_map.insert(src_id, created.id);
                        copied += 1;
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
    }

    let file_jobs: Vec<(CloudNode, String)> = files
        .into_iter()
        .take(300)
        .filter_map(|f| {
            id_map
                .get(&f.parent_id)
                .cloned()
                .map(|mapped_parent| (f, mapped_parent))
        })
        .collect();

    if !file_jobs.is_empty() {
        let file_max_streams =
            crate::gdrive::auto_cloud_write_streams(file_copy_accts.len(), 0).max(1);
        let file_concurrency = file_max_streams.min(file_jobs.len()).max(1);
        let file_accts_ref = &file_copy_accts;
        let w_pkey_ref = w_pkey.as_str();
        let mut file_stream = stream::iter(file_jobs)
            .map(|(f, mapped_parent)| async move {
                coord
                    .gdrive
                    .copy_file_pooled(
                        file_accts_ref,
                        w_pkey_ref,
                        w_strat,
                        w_cd,
                        dst_drive_id,
                        &f.id,
                        &mapped_parent,
                        Some(&f.name),
                    )
                    .await
            })
            .buffer_unordered(file_concurrency);

        let mut first_err: Option<anyhow::Error> = None;
        while let Some(res) = file_stream.next().await {
            match res {
                Ok(cf) => {
                    if let Err(e) = coord.db.upsert_node(&cf).await {
                        if first_err.is_none() {
                            first_err = Some(e);
                        }
                    } else {
                        copied += 1;
                    }
                }
                Err(e) => {
                    if first_err.is_none() {
                        first_err = Some(e);
                    }
                }
            }
        }
        if let Some(err) = first_err {
            return Err(err);
        }
    }

    Ok((copied, new_root))
}

pub async fn preview_file(coord: &SyncCoordinator, q: &FmPreviewQuery) -> Result<FmPreviewResp> {
    const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let allowed_roots_c = allowed_roots.clone();
        let coord_c = coord.clone();
        let item_id = q.item_id.clone();
        let (p, name, size, ext, media_kind, path_s) =
            tokio::task::spawn_blocking(move || -> Result<_> {
                let p = resolve_allowed_existing_path_with_roots(
                    &coord_c,
                    item_id.trim(),
                    &allowed_roots_c,
                )?;
                if !p.is_file() {
                    bail!("文件 '{}' 不存在或不是普通文件", item_id);
                }
                let name = p
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                let size = p.metadata().map(|m| m.len() as i64).unwrap_or(0);
                let (ext, media_kind) = classify_media_kind(&name, false);
                let path_s = p.to_string_lossy().replace('\\', "/");
                Ok((p, name, size, ext, media_kind, path_s))
            })
            .await
            .map_err(|e| anyhow!("本地文件预览校验任务异常: {}", e))??;

        if media_kind == "image" && ext != ".svg" {
            return Ok(FmPreviewResp {
                name,
                path: path_s,
                preview_kind: "image".into(),
                ext,
                size,
                editable: false,
                content: String::new(),
                strm_target_exists: None,
                strm_target_note: None,
            });
        }
        if media_kind == "strm" || media_kind == "text" || media_kind == "subtitle" || ext == ".svg"
        {
            let file = tokio::fs::File::open(&p).await?;
            let mut bytes = Vec::with_capacity((size.max(0) as usize).min(MAX_TEXT_BYTES + 1));
            file.take((MAX_TEXT_BYTES + 1) as u64)
                .read_to_end(&mut bytes)
                .await?;
            let editable = bytes.len() <= MAX_TEXT_BYTES;
            let slice = if bytes.len() > MAX_TEXT_BYTES {
                &bytes[..MAX_TEXT_BYTES]
            } else {
                &bytes
            };
            let content = String::from_utf8_lossy(slice).to_string();
            let (strm_target_exists, strm_target_note) = if media_kind == "strm" {
                let first = content.lines().next().unwrap_or("").trim().to_string();
                if first.starts_with("http://") || first.starts_with("https://") {
                    (None, Some("云端直链 URL（无需检测本地挂载路径）".into()))
                } else if !first.is_empty() {
                    let coord_strm = coord.clone();
                    tokio::task::spawn_blocking(move || {
                        if resolve_allowed_target_path_with_roots(
                            &coord_strm,
                            &first,
                            &allowed_roots,
                        )
                        .is_err()
                        {
                            (
                                None,
                                Some(
                                    "指向的本地路径不在允许的根目录范围内，已跳过存在性检测".into(),
                                ),
                            )
                        } else {
                            let exists = resolve_allowed_existing_path_with_roots(
                                &coord_strm,
                                &first,
                                &allowed_roots,
                            )
                            .is_ok();
                            (
                                Some(exists),
                                Some(if exists {
                                    "指向的本地挂载文件存在，可正常播放".into()
                                } else {
                                    "指向的本地路径当前不存在（请检查 Rclone 挂载或重名目录）"
                                        .into()
                                }),
                            )
                        }
                    })
                    .await
                    .map_err(|e| anyhow!("STRM 目标检测任务异常: {}", e))?
                } else {
                    (Some(false), Some("STRM 内容为空".into()))
                }
            } else {
                (None, None)
            };
            return Ok(FmPreviewResp {
                name,
                path: path_s,
                preview_kind: "text".into(),
                ext,
                size,
                editable,
                content,
                strm_target_exists,
                strm_target_note,
            });
        }
        return Ok(FmPreviewResp {
            name,
            path: path_s,
            preview_kind: "binary".into(),
            ext,
            size,
            editable: false,
            content: String::new(),
            strm_target_exists: None,
            strm_target_note: None,
        });
    }

    // Google Drive preview
    let drive_id_q = q.drive_id.trim().to_string();
    let item_id_q = q.item_id.trim().to_string();
    let (drive, acc, node, full_p) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db
                .get_node(&item_id_q)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            let full_p = db
                .resolve_node_path(&node.id)?
                .unwrap_or_else(|| format!("/{}/{}", drive.drive_name, node.name));
            Ok((drive, acc, node, full_p))
        })
        .await?;
    let (ext, media_kind) = classify_media_kind(&node.name, node.is_dir);

    if media_kind == "image" && ext != ".svg" {
        return Ok(FmPreviewResp {
            name: node.name,
            path: full_p,
            preview_kind: "image".into(),
            ext,
            size: node.size,
            editable: false,
            content: String::new(),
            strm_target_exists: None,
            strm_target_note: None,
        });
    }
    if (media_kind == "text" || media_kind == "subtitle" || media_kind == "strm" || ext == ".svg")
        && node.size <= MAX_TEXT_BYTES as i64
    {
        let bytes = coord
            .download_cloud_file_bytes(&drive, &acc, &node.id)
            .await?;
        let content = String::from_utf8_lossy(&bytes).to_string();
        let editable = !coord
            .resolve_drive_write_pool(&drive, &acc, None, false)
            .await
            .0
            .is_empty();
        return Ok(FmPreviewResp {
            name: node.name,
            path: full_p,
            preview_kind: "text".into(),
            ext,
            size: node.size,
            editable,
            content,
            strm_target_exists: None,
            strm_target_note: None,
        });
    }

    Ok(FmPreviewResp {
        name: node.name,
        path: full_p,
        preview_kind: "binary".into(),
        ext,
        size: node.size,
        editable: false,
        content: String::new(),
        strm_target_exists: None,
        strm_target_note: None,
    })
}

pub async fn save_file_content(coord: &SyncCoordinator, req: &FmSaveContentReq) -> Result<()> {
    if req.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_id = req.item_id.clone();
        let p = tokio::task::spawn_blocking(move || -> Result<PathBuf> {
            let p =
                resolve_allowed_target_path_with_roots(&coord_c, item_id.trim(), &allowed_roots)?;
            if is_protected_system_path(&p) {
                bail!("{}禁止写入受保护系统路径", ACCESS_DENIED_PREFIX);
            }
            if std::fs::symlink_metadata(&p)
                .map(|m| m.is_dir())
                .unwrap_or(false)
            {
                bail!("目标路径 '{}' 是目录，无法写入内容", item_id);
            }
            Ok(p)
        })
        .await
        .map_err(|e| anyhow!("本地写入路径校验任务异常: {}", e))??;
        tokio::fs::write(&p, req.content.as_bytes()).await?;
        return Ok(());
    }

    let drive_id_q = req.drive_id.trim().to_string();
    let item_id_q = req.item_id.trim().to_string();
    let (drive, acc, node) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db
                .get_node(&item_id_q)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            Ok((drive, acc, node))
        })
        .await?;
    let (write_accts, _, _, _) =
        resolve_drive_writable_pool_or_err(coord, &drive, &acc, false, "编辑云端文件").await?;
    let write_acc = &write_accts[0];
    let updated = coord
        .gdrive
        .upload_metadata_file(
            write_acc,
            &drive.drive_id,
            &node.parent_id,
            Some(&node.id),
            &node.name,
            req.content.as_bytes(),
        )
        .await?;
    let np_opt = coord
        .db
        .run_blocking_write(move |db| {
            let _ = db.record_self_upload(&updated.id, &updated.md5_checksum);
            let _ = db.upsert_node(&updated);
            Ok(db.resolve_node_path(&updated.id).ok().flatten())
        })
        .await
        .ok()
        .flatten();
    if let Some(np) = np_opt {
        notify_rclone_paths(
            coord,
            vec![RcloneRefreshHint {
                path: np,
                is_dir: false,
                is_deleted: false,
            }],
        )
        .await;
    }
    Ok(())
}

pub async fn open_raw_stream(
    coord: &SyncCoordinator,
    q: &FmPreviewQuery,
) -> Result<(Body, String)> {
    const MAX_RAW_BYTES: u64 = 32 * 1024 * 1024;
    const RAW_STREAM_CHUNK_BYTES: usize = 64 * 1024;

    let guess_ct = |name: &str| -> String {
        match file_ext_lower(name).as_str() {
            ".jpg" | ".jpeg" => "image/jpeg",
            ".png" => "image/png",
            ".webp" => "image/webp",
            ".gif" => "image/gif",
            _ => "application/octet-stream",
        }
        .to_string()
    };

    if q.medium == "local" {
        let allowed_roots = collect_allowed_local_roots(coord).await?;
        let coord_c = coord.clone();
        let item_id = q.item_id.clone();
        let (p, name) = tokio::task::spawn_blocking(move || -> Result<(PathBuf, String)> {
            let p =
                resolve_allowed_existing_path_with_roots(&coord_c, item_id.trim(), &allowed_roots)?;
            if !p.is_file() {
                bail!("文件不存在或不是普通文件");
            }
            let sz = p.metadata().map(|m| m.len()).unwrap_or(0);
            if sz > MAX_RAW_BYTES {
                bail!("文件超过 32MB 预览上限");
            }
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            Ok((p, name))
        })
        .await
        .map_err(|e| anyhow!("本地原始文件校验任务异常: {}", e))??;

        let file = tokio::fs::File::open(&p).await?;
        let limited = file.take(MAX_RAW_BYTES);
        let stream = futures::stream::try_unfold(limited, |mut reader| async move {
            let mut buf = vec![0u8; RAW_STREAM_CHUNK_BYTES];
            let n = reader.read(&mut buf).await?;
            if n == 0 {
                Ok::<_, std::io::Error>(None)
            } else {
                buf.truncate(n);
                Ok(Some((Bytes::from(buf), reader)))
            }
        });
        return Ok((Body::from_stream(stream), guess_ct(&name)));
    }

    let drive_id_q = q.drive_id.trim().to_string();
    let item_id_q = q.item_id.trim().to_string();
    let (drive, acc, node) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let node = db
                .get_node(&item_id_q)?
                .ok_or_else(|| anyhow!("云端文件不存在"))?;
            Ok((drive, acc, node))
        })
        .await?;
    if node.size > MAX_RAW_BYTES as i64 {
        bail!("云端文件超过 32MB 预览上限");
    }
    let resp = coord
        .download_cloud_file_stream(&drive, &acc, &node.id)
        .await?;
    if resp.content_length().is_some_and(|len| len > MAX_RAW_BYTES) {
        bail!("云端文件超过 32MB 预览上限");
    }
    let upstream = resp.bytes_stream();
    let bounded = futures::stream::try_unfold((upstream, 0u64), |(mut st, mut sent)| async move {
        match st.next().await {
            Some(Ok(chunk)) => {
                sent = sent.saturating_add(chunk.len() as u64);
                if sent > MAX_RAW_BYTES {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "云端文件超过 32MB 预览上限",
                    ));
                }
                Ok(Some((chunk, (st, sent))))
            }
            Some(Err(e)) => Err(std::io::Error::other(e)),
            None => Ok(None),
        }
    });
    Ok((Body::from_stream(bounded), guess_ct(&node.name)))
}

fn apply_sync_overrides(task: &mut SyncTask, req: &FmSyncSelectedReq) {
    if let Some(ref v) = req.local_mount_root {
        if !v.trim().is_empty() {
            task.local_mount_root = v.trim().to_string();
        }
    }
    if let Some(v) = req.strm_mode {
        task.strm_mode = v;
    }
    if let Some(v) = req.cloud_link_type {
        task.cloud_link_type = v;
    }
    if let Some(ref v) = req.cloud_base_url {
        task.cloud_base_url = v.trim().to_string();
    }
    if let Some(ref v) = req.cloud_url_suffix {
        task.cloud_url_suffix = v.trim().to_string();
    }
    if let Some(ref v) = req.strm_strip_prefix {
        task.strm_strip_prefix = v.trim().to_string();
    }
    if let Some(ref v) = req.strm_exts {
        task.strm_exts = v.trim().to_string();
    }
    if let Some(v) = req.min_video_size_mb {
        task.min_video_size_mb = v;
    }
    if let Some(ref v) = req.exclude_keywords {
        task.exclude_keywords = v.trim().to_string();
    }
    if let Some(v) = req.skip_bdmv_fragments {
        task.skip_bdmv_fragments = v;
    }
    if let Some(v) = req.force_overwrite_strm {
        task.force_overwrite_strm = v;
    }
    if let Some(v) = req.download_missing_meta {
        task.download_missing_meta = v;
    }
    if let Some(v) = req.meta_download_source {
        task.meta_download_source = v;
    }
    if let Some(ref v) = req.meta_exts {
        task.meta_exts = v.trim().to_string();
    }
    if let Some(v) = req.conflict_policy {
        task.conflict_policy = v;
    }
    if let Some(ref v) = req.upload_meta_whitelist {
        task.upload_meta_whitelist = v.trim().to_string();
    }
}

pub async fn sync_selected_from_cloud(
    coord: &SyncCoordinator,
    req: &FmSyncSelectedReq,
) -> Result<FmSyncSelectedResp> {
    let drive_id_q = req.drive_id.trim().to_string();
    let task_id_q = req.task_id.trim().to_string();
    let first_item_id = req.item_ids.first().cloned();
    let (drive, acc, maybe_task, first_node_path) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("未找到网盘绑定账号"))?;
            let maybe_task = if !task_id_q.is_empty() {
                Some(
                    db.get_task(&task_id_q)?
                        .ok_or_else(|| anyhow!("同步任务不存在"))?,
                )
            } else {
                None
            };
            let first_node_path = first_item_id
                .as_deref()
                .and_then(|id| db.resolve_node_path(id).ok().flatten())
                .unwrap_or_default();
            Ok((drive, acc, maybe_task, first_node_path))
        })
        .await?;
    let cfg = coord.db.load_config()?;

    let (mut base_task, out_root, monitor_prefix) = if let Some(t) = maybe_task {
        let mappings = t.effective_mappings();
        // Pick mapping whose cloud_path best matches the first selected node, or fallback to first mapping
        let chosen = mappings
            .iter()
            .find(|m| {
                let pfx =
                    SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
                !first_node_path.is_empty()
                    && (first_node_path == pfx || first_node_path.starts_with(&format!("{}/", pfx)))
            })
            .cloned()
            .unwrap_or_else(|| mappings.into_iter().next().unwrap());
        let root = if !req.output_dir.trim().is_empty() {
            PathBuf::from(req.output_dir.trim())
        } else {
            SyncCoordinator::resolve_mapping_strm_root(
                Path::new(&t.strm_output_dir),
                &chosen.strm_sub_dir,
            )
        };
        let mut scoped = t.clone();
        scoped.local_mount_root =
            SyncCoordinator::resolve_mapping_mount_root(&t, &drive.drive_name, &chosen);
        let prefix =
            SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &chosen.cloud_path);
        (scoped, root, prefix)
    } else {
        if req.output_dir.trim().is_empty() {
            bail!("请选择关联同步任务或填写本地输出目录");
        }
        let d = &cfg.strm_defaults;
        let synthetic = SyncTask {
            id: "fm-adhoc".into(),
            name: "文件管理手动同步".into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: format!("/{}", drive.drive_name),
            cloud_monitor_folder_id: drive.drive_id.clone(),
            local_mount_root: String::new(),
            strm_output_dir: req.output_dir.trim().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: d.default_strm_mode,
            cloud_link_type: d.default_cloud_link_type,
            cloud_base_url: d.default_cloud_base_url.clone(),
            cloud_url_suffix: d.default_cloud_url_suffix.clone(),
            strm_strip_prefix: String::new(),
            strm_exts: d.default_strm_exts.clone(),
            min_video_size_mb: d.default_min_video_size_mb,
            exclude_keywords: d.default_exclude_keywords.clone(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: d.default_meta_exts.clone(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: d.default_upload_whitelist.clone(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        (
            synthetic,
            PathBuf::from(req.output_dir.trim()),
            format!("/{}", drive.drive_name),
        )
    };

    apply_sync_overrides(&mut base_task, req);

    let allowed_roots = Arc::new(collect_allowed_local_roots(coord).await?);
    let allowed_roots_init = Arc::clone(&allowed_roots);
    let coord_init = coord.clone();
    let out_root_raw = out_root;
    let mount_root_raw = base_task.local_mount_root.clone();
    let need_local_mount = base_task.meta_download_source == MetaDownloadSource::LocalMount
        && !mount_root_raw.trim().is_empty();
    let dry_run = req.dry_run;
    let (out_root, validated_mount) = tokio::task::spawn_blocking(move || -> Result<_> {
        let out_root = resolve_allowed_target_path_with_roots(
            &coord_init,
            &out_root_raw.to_string_lossy(),
            &allowed_roots_init,
        )?;
        let validated_mount = if need_local_mount {
            let valid_mount = resolve_allowed_existing_path_with_roots(
                &coord_init,
                mount_root_raw.trim(),
                &allowed_roots_init,
            )?;
            Some(path_to_display_slash(&valid_mount))
        } else {
            None
        };
        if !dry_run {
            std::fs::create_dir_all(&out_root)?;
        }
        Ok((out_root, validated_mount))
    })
    .await
    .map_err(|e| anyhow!("同步输出目录校验任务异常: {}", e))??;
    if let Some(valid_mount) = validated_mount {
        base_task.local_mount_root = valid_mount;
    }

    let strm_exts = parse_ext_set(&base_task.strm_exts);
    let meta_exts = parse_ext_set(&base_task.meta_exts);
    let upload_exts = parse_ext_set(&base_task.upload_meta_whitelist);
    let exclude_kw = parse_keywords(&base_task.exclude_keywords);
    let min_bytes = (base_task.min_video_size_mb as i64) * 1024 * 1024;

    // Collect candidate (CloudNode, full_cloud_path) in one batched DB read
    let item_ids_q = req.item_ids.clone();
    let drive_id_q = drive.drive_id.clone();
    let drive_name_q = drive.drive_name.clone();
    let notify_rclone_q = req.notify_rclone;
    let (candidates, rclone_hints) = coord
        .db
        .run_blocking(move |db| {
            let mut candidates: Vec<(CloudNode, String)> = Vec::new();
            let mut rclone_hints = Vec::new();
            let mut seen_ids = HashSet::new();
            for id in &item_ids_q {
                let Some(node) = db.get_node(id)? else {
                    continue;
                };
                if node.is_dir {
                    let folder_full = db
                        .resolve_node_path(&node.id)?
                        .unwrap_or_else(|| format!("/{}/{}", drive_name_q, node.name));
                    if notify_rclone_q {
                        rclone_hints.push(RcloneRefreshHint {
                            path: folder_full.clone(),
                            is_dir: true,
                            is_deleted: false,
                        });
                    }
                    let sub = db.list_subtree_files_with_rel_path(&drive_id_q, &node.id)?;
                    for (child, rel) in sub {
                        if !child.is_dir && seen_ids.insert(child.id.clone()) {
                            candidates.push((
                                child,
                                format!("{}/{}", folder_full.trim_end_matches('/'), rel),
                            ));
                        }
                    }
                } else if seen_ids.insert(node.id.clone()) {
                    let full = db.resolve_node_path(&node.id)?.unwrap_or_else(|| {
                        format!(
                            "/{}/{}",
                            Database::sanitize_drive_segment(&drive_name_q),
                            Database::sanitize_drive_segment(&node.name)
                        )
                    });
                    if notify_rclone_q {
                        rclone_hints.push(RcloneRefreshHint {
                            path: full.clone(),
                            is_dir: false,
                            is_deleted: false,
                        });
                    }
                    candidates.push((node, full));
                }
            }
            Ok((candidates, rclone_hints))
        })
        .await?;

    let coord_scan = coord.clone();
    let allowed_roots_scan = Arc::clone(&allowed_roots);
    let out_root_scan = out_root.clone();
    let base_task_scan = base_task.clone();
    let drive_name_scan = drive.drive_name.clone();
    let acc_read_only_lock = acc.read_only_lock;
    let (mut out, mut events, pending_dls, pending_ups) =
        tokio::task::spawn_blocking(move || -> Result<_> {
            let mut out = FmSyncSelectedResp {
                dry_run,
                output_dir: path_to_display_slash(&out_root_scan),
                succeeded: 0,
                failed: 0,
                strm_created: 0,
                strm_updated: 0,
                meta_downloaded: 0,
                meta_uploaded: 0,
                skipped: 0,
                messages: Vec::new(),
                errors: Vec::new(),
            };
            let mut events = Vec::new();
            let mut pending_dls: Vec<MetaDownloadItem> = Vec::new();
            let mut pending_ups: Vec<MetaUploadItem> = Vec::new();

            for (node, full_cp) in candidates {
                let rel = SyncCoordinator::strip_monitor_scope(&full_cp, &monitor_prefix)
                    .unwrap_or_else(|| {
                        full_cp
                            .trim_start_matches(&format!("/{}/", drive_name_scan))
                            .trim_start_matches('/')
                            .to_string()
                    });

                if is_excluded_by_keywords(&rel, &exclude_kw) {
                    out.skipped += 1;
                    continue;
                }
                if base_task_scan.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel) {
                    out.skipped += 1;
                    continue;
                }

                let ext = file_ext_lower(&node.name);

                // 1. Video -> STRM
                if strm_exts.contains(&ext) {
                    if node.size > 0 && node.size < min_bytes {
                        out.skipped += 1;
                        continue;
                    }
                    let sp = match target_strm_file_path(&out_root_scan, &rel).and_then(|p| {
                        resolve_allowed_target_path_with_roots(
                            &coord_scan,
                            &p.to_string_lossy(),
                            &allowed_roots_scan,
                        )
                    }) {
                        Ok(p) => p,
                        Err(e) => {
                            tracing::warn!(
                                rel = %rel,
                                error = %e,
                                "Skipping unsafe STRM path during fm sync_selected"
                            );
                            out.failed += 1;
                            out.errors.push(format!("{}: {}", rel, e));
                            continue;
                        }
                    };
                    let sp_display = path_to_display_slash(&sp);
                    let link = build_strm_content(&base_task_scan, &full_cp, &rel);
                    match write_strm_if_changed(
                        &sp,
                        &link,
                        base_task_scan.force_overwrite_strm,
                        dry_run,
                    ) {
                        Ok(StrmWriteOutcome::Created) => {
                            out.strm_created += 1;
                            out.succeeded += 1;
                            if out.messages.len() < 150 {
                                out.messages
                                    .push(format!("[+STRM] {}\n↳ 写入内容：{}", sp_display, link));
                            }
                            events.push(DownstreamChangeEvent {
                                action: "create".into(),
                                media_kind: "strm".into(),
                                is_dir: false,
                                cloud_rel_path: full_cp,
                                local_path: sp.to_string_lossy().to_string(),
                                file_size: node.size,
                            });
                        }
                        Ok(StrmWriteOutcome::Updated) => {
                            out.strm_updated += 1;
                            out.succeeded += 1;
                            if out.messages.len() < 150 {
                                out.messages
                                    .push(format!("[~STRM] {}\n↳ 写入内容：{}", sp_display, link));
                            }
                            events.push(DownstreamChangeEvent {
                                action: "create".into(),
                                media_kind: "strm".into(),
                                is_dir: false,
                                cloud_rel_path: full_cp,
                                local_path: sp.to_string_lossy().to_string(),
                                file_size: node.size,
                            });
                        }
                        Ok(StrmWriteOutcome::Unchanged) => {
                            out.skipped += 1;
                            if dry_run && out.messages.len() < 30 {
                                out.messages.push(format!(
                                    "[=已一致] {}\n↳ 写入内容：{}",
                                    sp_display, link
                                ));
                            }
                        }
                        Err(e) => {
                            out.failed += 1;
                            out.errors.push(format!("{}: {}", sp_display, e));
                        }
                    }
                    continue;
                }

                // 2. Metadata -> Download / Overwrite / Upload based on policy
                if meta_exts.contains(&ext) {
                    let dst = match join_rel_path(&out_root_scan, &rel).and_then(|p| {
                        resolve_allowed_target_path_with_roots(
                            &coord_scan,
                            &p.to_string_lossy(),
                            &allowed_roots_scan,
                        )
                    }) {
                        Ok(p) => p,
                        Err(e) => {
                            tracing::warn!(
                                rel = %rel,
                                error = %e,
                                "Skipping unsafe metadata path during fm sync_selected"
                            );
                            out.failed += 1;
                            out.errors.push(format!("{}: {}", rel, e));
                            continue;
                        }
                    };
                    let local_exists = dst.exists();
                    let same_content = if local_exists {
                        if !node.md5_checksum.is_empty() {
                            compute_file_md5(&dst)
                                .map(|m| m.eq_ignore_ascii_case(&node.md5_checksum))
                                .unwrap_or(false)
                        } else {
                            dst.metadata().map(|m| m.len() as i64).unwrap_or(-1) == node.size
                        }
                    } else {
                        false
                    };
                    let local_mtime = dst
                        .metadata()
                        .and_then(|m| m.modified())
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_secs() as i64)
                        .unwrap_or(0);
                    let can_upload = !acc_read_only_lock
                        && upload_exts.contains(&ext)
                        && !is_stream_tech_cache(&node.name);

                    let dec = evaluate_alive_metadata(
                        &base_task_scan,
                        AliveMetaInput {
                            cloud_exists: true,
                            local_exists,
                            same_content,
                            cloud_mtime: node.modified_time,
                            local_mtime,
                            cloud_explicitly_deleted_event: false,
                            allowed_for_upload: can_upload,
                        },
                    );

                    match dec {
                        AliveMetaDecision::DownloadFromCloud
                        | AliveMetaDecision::OverwriteLocalFromCloud => {
                            let is_overwrite = dec == AliveMetaDecision::OverwriteLocalFromCloud;
                            let dst_display = path_to_display_slash(&dst);
                            if dry_run {
                                out.meta_downloaded += 1;
                                out.succeeded += 1;
                                if out.messages.len() < 150 {
                                    out.messages.push(format!(
                                        "[{}元数据] {}",
                                        if is_overwrite { "~" } else { "+" },
                                        dst_display
                                    ));
                                }
                                continue;
                            }
                            let use_local_mount = base_task_scan.meta_download_source
                                == MetaDownloadSource::LocalMount
                                && !base_task_scan.local_mount_root.trim().is_empty();
                            pending_dls.push(MetaDownloadItem {
                                node,
                                full_cp,
                                rel_path: rel,
                                dst,
                                dst_display,
                                is_overwrite,
                                use_local_mount,
                                local_mount_root: base_task_scan.local_mount_root.clone(),
                            });
                        }
                        AliveMetaDecision::UploadOverwriteToCloud => {
                            if dry_run {
                                out.meta_uploaded += 1;
                                out.succeeded += 1;
                                if out.messages.len() < 150 {
                                    out.messages.push(format!("[↑回传元数据] {}", rel));
                                }
                                continue;
                            }
                            pending_ups.push(MetaUploadItem {
                                drive_id: node.drive_id,
                                parent_id: node.parent_id,
                                existing_file_id: Some(node.id),
                                file_name: node.name,
                                rel_path: rel,
                                src: dst,
                            });
                        }
                        AliveMetaDecision::NoOp
                        | AliveMetaDecision::UploadNewToCloud
                        | AliveMetaDecision::DeleteLocal => {
                            out.skipped += 1;
                        }
                    }
                }
            }
            Ok((out, events, pending_dls, pending_ups))
        })
        .await
        .map_err(|e| anyhow!("同步扫描与 STRM 写入任务异常: {}", e))??;

    let transfer_pipeline = MetadataTransferPipeline::new(coord.gdrive.clone(), coord.db.clone());

    // Concurrent SA-pooled metadata downloads for selected items (with dynamic 429 concurrency backoff)
    if !req.dry_run && !pending_dls.is_empty() {
        let (read_accts, read_pkey, read_strat, _pc, read_cd) =
            coord.resolve_drive_read_pool(&drive, &acc).await;
        let read_projects = crate::gdrive::count_distinct_projects(&read_accts);
        let desired_conc = req.concurrency.filter(|c| *c > 0).unwrap_or_else(|| {
            let (cfg, cap) = if !req.task_id.trim().is_empty() {
                (base_task.num_threads, base_task.meta_download_cap)
            } else {
                (0, 0)
            };
            SyncCoordinator::resolve_meta_download_streams(
                cfg,
                read_accts.len(),
                read_projects,
                cap,
                false,
                pending_dls.len(),
            )
        });
        let read_pool = MetaReadPool {
            accounts: Arc::new(read_accts),
            pool_key: read_pkey,
            strategy: read_strat,
            cooldown_base_secs: read_cd,
        };
        let coord_rl = coord.clone();
        let coord_lm = coord.clone();
        let roots_lm = Arc::clone(&allowed_roots);
        let dl_outcome = transfer_pipeline
            .download_batch(
                pending_dls,
                &read_pool,
                MetaDownloadOptions {
                    drive_id: drive.drive_id.clone(),
                    concurrency: desired_conc,
                    control: None,
                    stream_to_path: true,
                    local_mount_resolver: Some(Arc::new(move |raw_src: &Path| {
                        resolve_allowed_existing_path_with_roots(
                            &coord_lm,
                            &raw_src.to_string_lossy(),
                            &roots_lm,
                        )
                    })),
                    on_rate_limit_backoff: Some(Arc::new(move |prev, next| {
                        coord_rl.emit_log(
                            "WARN",
                            "FileManager",
                            format!(
                                "文件管理元数据并发拉取检测到连续 429 限流，自动降速：{} → {} 并发",
                                prev, next
                            ),
                        );
                    })),
                    on_progress: None,
                },
            )
            .await;

        out.meta_downloaded += dl_outcome.downloaded;
        out.succeeded += dl_outcome.downloaded;
        for (_, item) in dl_outcome.succeeded_items {
            if out.messages.len() < 150 {
                out.messages.push(format!(
                    "[{}元数据] {}",
                    if item.is_overwrite { "~" } else { "+" },
                    item.dst_display
                ));
            }
        }
        events.extend(dl_outcome.events.into_iter().flatten());
        for (rel, err) in dl_outcome.errors {
            out.failed += 1;
            out.errors.push(format!("元数据 {}: {}", rel, err));
        }
    }

    // Gentle concurrent metadata uploads for selected items
    if !req.dry_run && !pending_ups.is_empty() {
        let (w_accts, w_pkey, w_strat, w_cd) = coord
            .resolve_drive_write_pool(&drive, &acc, None, false)
            .await;
        if w_accts.is_empty() {
            for item in pending_ups {
                out.failed += 1;
                out.errors.push(format!(
                    "回传 {}: 无可用可写账号（请检查只读锁或共享盘写权限）",
                    item.rel_path
                ));
            }
        } else {
            let up_conc = SyncCoordinator::resolve_meta_upload_streams(
                base_task.meta_upload_streams,
                w_accts.len(),
                base_task.meta_upload_cap,
                pending_ups.len(),
            );
            let write_pool = MetaWritePool {
                accounts: Arc::new(w_accts),
                pool_key: w_pkey,
                strategy: w_strat,
                cooldown_base_secs: w_cd,
            };
            let up_outcome = transfer_pipeline
                .upload_batch(
                    pending_ups,
                    &write_pool,
                    MetaUploadOptions {
                        concurrency: up_conc,
                        use_resumable: true,
                        upsert_node_immediately: true,
                        control: None,
                    },
                )
                .await;
            for (rel, _node) in up_outcome.uploaded_items {
                out.meta_uploaded += 1;
                out.succeeded += 1;
                if out.messages.len() < 150 {
                    out.messages.push(format!("[↑回传元数据] {}", rel));
                }
            }
            for (rel, err) in up_outcome.errors {
                out.failed += 1;
                out.errors.push(format!("{} 回传: {}", rel, err));
            }
        }
    }

    if !req.dry_run && req.notify_rclone && !rclone_hints.is_empty() {
        let rc_logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &rclone_hints,
                false,
            )
            .await;
        for msg in rc_logs {
            coord.emit_log("INFO", "Rclone", msg);
        }
    }

    if !req.dry_run && req.notify_emby && !events.is_empty() {
        let emby_logs = coord
            .dispatcher
            .notify_emby_changes(
                &cfg.emby_servers,
                &events,
                &[out_root.to_string_lossy().to_string()],
            )
            .await;
        for msg in emby_logs {
            coord.emit_log("INFO", "Emby", msg);
        }
    }

    Ok(out)
}

pub async fn compare_cloud_vs_local_strm(
    coord: &SyncCoordinator,
    req: &FmCompareStrmReq,
) -> Result<FmCompareStrmResp> {
    let drive_id_q = req.drive_id.trim().to_string();
    let folder_id_q = req.folder_id.trim().to_string();
    let task_id_q = req.task_id.trim().to_string();
    let (drive, cloud_path, maybe_task, sub) = coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_q)?
                .ok_or_else(|| anyhow!("网盘不存在"))?;
            let fid = if folder_id_q.is_empty() {
                drive.drive_id.clone()
            } else {
                folder_id_q
            };
            let cloud_path = if fid == drive.drive_id {
                format!("/{}", drive.drive_name)
            } else {
                db.resolve_node_path(&fid)?
                    .unwrap_or_else(|| format!("/{}", drive.drive_name))
            };
            let maybe_task = if !task_id_q.is_empty() {
                Some(
                    db.get_task(&task_id_q)?
                        .ok_or_else(|| anyhow!("同步任务不存在"))?,
                )
            } else {
                None
            };
            let sub = db.list_subtree_files_with_rel_path(&drive.drive_id, &fid)?;
            Ok((drive, cloud_path, maybe_task, sub))
        })
        .await?;

    let (local_strm_dir, strm_exts, min_bytes) = if let Some(t) = maybe_task {
        let m = t.effective_mappings().into_iter().next().unwrap();
        let base_strm = SyncCoordinator::resolve_mapping_strm_root(
            Path::new(&t.strm_output_dir),
            &m.strm_sub_dir,
        );
        let monitor_prefix =
            SyncCoordinator::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
        let sub_dir =
            if let Some(rel) = SyncCoordinator::strip_monitor_scope(&cloud_path, &monitor_prefix) {
                base_strm.join(rel.replace('/', std::path::MAIN_SEPARATOR_STR))
            } else {
                base_strm
            };
        (
            sub_dir,
            parse_ext_set(&t.strm_exts),
            (t.min_video_size_mb as i64) * 1024 * 1024,
        )
    } else {
        if req.local_strm_dir.trim().is_empty() {
            bail!("请选择关联同步任务或填写本地 STRM 目录");
        }
        let d = &coord.db.load_config()?.strm_defaults;
        (
            PathBuf::from(req.local_strm_dir.trim()),
            parse_ext_set(&d.default_strm_exts),
            (d.default_min_video_size_mb as i64) * 1024 * 1024,
        )
    };

    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    tokio::task::spawn_blocking(move || {
        let local_strm_dir = resolve_allowed_target_path_with_roots_for_data_dir(
            data_dir.as_deref(),
            &local_strm_dir.to_string_lossy(),
            &allowed_roots,
        )?;
        let mut expected_rel_strms: HashSet<String> = HashSet::new();
        let mut missing_local: Vec<FmCompareMissingItem> = Vec::new();
        let mut matched_count = 0usize;

        for (node, rel_path) in sub {
            if node.is_dir {
                continue;
            }
            let ext = file_ext_lower(&node.name);
            if !strm_exts.contains(&ext) {
                continue;
            }
            if node.size > 0 && node.size < min_bytes {
                continue;
            }
            let sp = match target_strm_file_path(&local_strm_dir, &rel_path) {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %rel_path,
                        error = %e,
                        "Skipping unsafe STRM path during folder compare"
                    );
                    continue;
                }
            };
            let strm_rel = sp
                .strip_prefix(&local_strm_dir)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_else(|_| rel_path.clone());
            if !expected_rel_strms.insert(strm_rel) {
                continue;
            }
            if sp.exists() {
                matched_count += 1;
            } else if missing_local.len() < 500 {
                missing_local.push(FmCompareMissingItem {
                    node_id: node.id,
                    rel_path,
                    size: node.size,
                });
            }
        }

        let mut orphan_local: Vec<FmCompareOrphanItem> = Vec::new();
        if local_strm_dir.exists() {
            for entry in WalkDir::new(&local_strm_dir)
                .follow_links(false)
                .into_iter()
                .flatten()
            {
                let p = entry.path();
                if check_symlink_confined_for_data_dir(data_dir.as_deref(), p, &allowed_roots)
                    .is_err()
                {
                    continue;
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                if file_ext_lower(&entry.file_name().to_string_lossy()) != ".strm" {
                    continue;
                }
                if let Ok(rel) = p.strip_prefix(&local_strm_dir) {
                    let rel_s = rel.to_string_lossy().replace('\\', "/");
                    if !expected_rel_strms.contains(&rel_s) && orphan_local.len() < 500 {
                        orphan_local.push(FmCompareOrphanItem {
                            local_path: p.to_string_lossy().replace('\\', "/"),
                            rel_path: rel_s,
                        });
                    }
                }
            }
        }

        Ok(FmCompareStrmResp {
            cloud_path,
            local_strm_dir: path_to_display_slash(&local_strm_dir),
            matched_count,
            missing_local,
            orphan_local,
        })
    })
    .await
    .map_err(|e| anyhow!("compare strm task failed: {}", e))?
}

pub async fn notify_refresh_paths(
    coord: &SyncCoordinator,
    req: &FmNotifyRefreshReq,
) -> Result<FmOpResult> {
    let cfg = coord.db.load_config()?;
    let mut out = FmOpResult {
        succeeded: 0,
        failed: 0,
        messages: Vec::new(),
        errors: Vec::new(),
    };
    if req.paths.is_empty() {
        return Ok(out);
    }

    let drive_prefix = if req.medium == "gdrive" && !req.drive_id.trim().is_empty() {
        coord
            .db
            .get_drive(req.drive_id.trim())
            .await?
            .map(|d| format!("/{}", d.drive_name.trim_matches('/')))
    } else {
        None
    };

    let normalized_paths: Vec<String> = req
        .paths
        .iter()
        .map(|raw| {
            let p = raw.trim().replace('\\', "/");
            if let Some(ref prefix) = drive_prefix {
                if p == *prefix || p.starts_with(&format!("{}/", prefix)) {
                    p
                } else {
                    let rel = p.trim_start_matches('/');
                    if rel.is_empty() {
                        prefix.clone()
                    } else {
                        format!("{}/{}", prefix, rel)
                    }
                }
            } else {
                p
            }
        })
        .collect();

    if req.refresh_rclone {
        let hints: Vec<RcloneRefreshHint> = normalized_paths
            .iter()
            .map(|p| RcloneRefreshHint {
                path: p.clone(),
                is_dir: true,
                is_deleted: false,
            })
            .collect();
        let logs = coord
            .dispatcher
            .notify_rclone(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                &hints,
                true,
            )
            .await;
        for m in logs {
            coord.emit_log("INFO", "Rclone", m.clone());
            out.messages.push(m);
            out.succeeded += 1;
        }
    }

    if req.refresh_emby {
        if req.medium == "gdrive" {
            let note = "云端路径直接通知 Emby 依赖「媒体服务器」中的路径映射；若未映射，建议切换到对应本地 STRM 目录触发刷新。".to_string();
            coord.emit_log("WARN", "Emby", note.clone());
            out.messages.push(note);
        }
        let events: Vec<DownstreamChangeEvent> = normalized_paths
            .iter()
            .map(|p| DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: p.clone(),
                local_path: p.clone(),
                file_size: 0,
            })
            .collect();
        let logs = coord
            .dispatcher
            .notify_emby_changes(&cfg.emby_servers, &events, &[])
            .await;
        for m in logs {
            coord.emit_log("INFO", "Emby", m.clone());
            out.messages.push(m);
            out.succeeded += 1;
        }
    }

    Ok(out)
}

pub async fn organize_local_dir(
    coord: &SyncCoordinator,
    req: &FmLocalOrganizeReq,
) -> Result<FmLocalOrganizeResp> {
    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    let root_path = req.root_path.clone();
    let dry_run = req.dry_run;
    let clean_zero_files = req.clean_zero_files;
    let clean_orphan_metas = req.clean_orphan_metas;
    let clean_empty_dirs = req.clean_empty_dirs;

    tokio::task::spawn_blocking(move || {
        let root = resolve_allowed_existing_path_with_roots_for_data_dir(
            data_dir.as_deref(),
            root_path.trim(),
            &allowed_roots,
        )?;
        if is_protected_system_path(&root) {
            bail!("{}禁止对系统根目录执行整理", ACCESS_DENIED_PREFIX);
        }
        if !root.is_dir() {
            bail!("本地目录 '{}' 不是目录", root_path);
        }

        let mut resp = FmLocalOrganizeResp {
            root_path: path_to_display_slash(&root),
            dry_run,
            empty_dirs: 0,
            orphan_metas: 0,
            zero_files: 0,
            deleted_total: 0,
            items: Vec::new(),
            errors: Vec::new(),
        };

        // Index which directories (and their ancestors) contain at least one video or .strm file
        let mut dirs_with_media: HashSet<PathBuf> = HashSet::new();
        let mut dirs_with_descendant_media: HashSet<PathBuf> = HashSet::new();
        let mut all_files: Vec<PathBuf> = Vec::new();
        let mut all_dirs: Vec<PathBuf> = Vec::new();

        for entry in WalkDir::new(&root)
            .follow_links(false)
            .into_iter()
            .flatten()
        {
            let p = entry.path().to_path_buf();
            if let Err(e) =
                check_symlink_confined_for_data_dir(data_dir.as_deref(), &p, &allowed_roots)
            {
                resp.errors.push(e.to_string());
                continue;
            }
            if entry.path_is_symlink() {
                // Never follow or delete symlinks during local organize
                continue;
            }
            if entry.file_type().is_dir() {
                if p != root {
                    all_dirs.push(p);
                }
            } else if entry.file_type().is_file() {
                let fname = entry.file_name().to_string_lossy();
                let ext = file_ext_lower(&fname);
                if ext == ".strm" || VIDEO_EXTS.contains(&ext.as_str()) {
                    if let Some(parent) = p.parent() {
                        dirs_with_media.insert(parent.to_path_buf());
                        let mut cur = parent.to_path_buf();
                        while cur.starts_with(&root) {
                            dirs_with_descendant_media.insert(cur.clone());
                            match cur.parent() {
                                Some(pp) if pp != cur => cur = pp.to_path_buf(),
                                _ => break,
                            }
                        }
                    }
                }
                all_files.push(p);
            }
        }

        let mut deleted_paths: HashSet<PathBuf> = HashSet::new();

        // 1. 0-byte files
        if clean_zero_files {
            for f in &all_files {
                if std::fs::symlink_metadata(f)
                    .map(|m| !m.file_type().is_symlink() && m.len() == 0)
                    .unwrap_or(false)
                {
                    resp.zero_files += 1;
                    if !dry_run {
                        match std::fs::remove_file(f) {
                            Ok(_) => {
                                resp.deleted_total += 1;
                                deleted_paths.insert(f.clone());
                            }
                            Err(e) => resp.errors.push(format!("{}: {}", f.display(), e)),
                        }
                    } else {
                        deleted_paths.insert(f.clone());
                    }
                    if resp.items.len() < 300 {
                        resp.items.push(FmLocalOrganizeItem {
                            kind: "zero_file".into(),
                            path: f.to_string_lossy().replace('\\', "/"),
                            detail: "0 字节空文件".into(),
                        });
                    }
                }
            }
        }

        // 2. Orphan metadata files (NFO/images/subtitles in folders with no video/STRM)
        if clean_orphan_metas {
            for f in &all_files {
                if deleted_paths.contains(f) {
                    continue;
                }
                let fname = f
                    .file_name()
                    .map(|n| n.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                let ext = file_ext_lower(&fname);
                if !META_ORGANIZE_EXTS.contains(&ext.as_str()) {
                    continue;
                }
                let Some(parent) = f.parent() else { continue };
                if dirs_with_media.contains(parent) {
                    continue;
                }
                // Protect show-root metadata if any child Season folder still has media
                if SHOW_ROOT_META_NAMES.contains(&fname.as_str())
                    && dirs_with_descendant_media.contains(parent)
                {
                    continue;
                }
                resp.orphan_metas += 1;
                if !dry_run {
                    match std::fs::remove_file(f) {
                        Ok(_) => {
                            resp.deleted_total += 1;
                            deleted_paths.insert(f.clone());
                        }
                        Err(e) => resp.errors.push(format!("{}: {}", f.display(), e)),
                    }
                } else {
                    deleted_paths.insert(f.clone());
                }
                if resp.items.len() < 300 {
                    resp.items.push(FmLocalOrganizeItem {
                        kind: "orphan_meta".into(),
                        path: f.to_string_lossy().replace('\\', "/"),
                        detail: "所在目录无对应视频或 STRM".into(),
                    });
                }
            }
        }

        // 3. Bottom-up empty directories
        if clean_empty_dirs {
            all_dirs.sort_by_key(|a| std::cmp::Reverse(a.components().count()));
            for d in all_dirs {
                let is_empty_after = if dry_run {
                    std::fs::read_dir(&d)
                        .map(|rd| rd.flatten().all(|e| deleted_paths.contains(&e.path())))
                        .unwrap_or(false)
                } else {
                    std::fs::read_dir(&d)
                        .map(|mut rd| rd.next().is_none())
                        .unwrap_or(false)
                };
                if is_empty_after {
                    resp.empty_dirs += 1;
                    if !dry_run {
                        match std::fs::remove_dir(&d) {
                            Ok(_) => {
                                resp.deleted_total += 1;
                                deleted_paths.insert(d.clone());
                            }
                            Err(e) => resp.errors.push(format!("{}: {}", d.display(), e)),
                        }
                    } else {
                        deleted_paths.insert(d.clone());
                    }
                    if resp.items.len() < 300 {
                        resp.items.push(FmLocalOrganizeItem {
                            kind: "empty_dir".into(),
                            path: d.to_string_lossy().replace('\\', "/"),
                            detail: "空文件夹".into(),
                        });
                    }
                }
            }
        }

        Ok(resp)
    })
    .await
    .map_err(|e| anyhow!("organize local dir task failed: {}", e))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_smart_batch_rename_episode_regex_and_conflict_detection() {
        let items = vec![
            FmBatchRenameItemInput {
                id: "1".into(),
                name: "[LoliHouse] 葬送的芙莉莲 - 01 [1080p].mkv".into(),
                is_dir: false,
                parent_id: "p1".into(),
            },
            FmBatchRenameItemInput {
                id: "2".into(),
                name: "[LoliHouse] 葬送的芙莉莲 - 02 [1080p].mkv".into(),
                is_dir: false,
                parent_id: "p1".into(),
            },
        ];
        let mut siblings = HashMap::new();
        siblings.insert(
            "p1".to_string(),
            items.iter().map(|i| i.name.clone()).collect(),
        );

        // 1. Episode template formatting with season & offset
        let rule_ep = FmBatchRenameRule {
            mode: "episode".into(),
            find: String::new(),
            replace: String::new(),
            use_regex: false,
            case_sensitive: false,
            include_ext: false,
            prefix: String::new(),
            suffix: String::new(),
            trim_start: 0,
            trim_end: 0,
            title: "葬送的芙莉莲".into(),
            season: Some(1),
            ep_offset: 0,
            ep_pad: 2,
            keep_tags: true,
            start_num: 1,
            step: 1,
            template: "{title} S{season}E{ep}{tags}{ext}".into(),
        };
        let rows = compute_batch_rename_preview(&items, &rule_ep, &siblings).unwrap();
        assert_eq!(rows[0].new_name, "葬送的芙莉莲 S01E01 [1080p].mkv");
        assert_eq!(rows[1].new_name, "葬送的芙莉莲 S01E02 [1080p].mkv");
        assert!(rows.iter().all(|r| r.conflict.is_none() && r.changed));

        // 2. Duplicate target collision must be flagged
        let rule_dup = FmBatchRenameRule {
            mode: "sequence".into(),
            template: "SameName{ext}".into(),
            ..rule_ep.clone()
        };
        let dup_rows = compute_batch_rename_preview(&items, &rule_dup, &siblings).unwrap();
        assert!(dup_rows.iter().all(|r| r.conflict.is_some()));

        // 3. Regex find & replace
        let rule_re = FmBatchRenameRule {
            mode: "replace".into(),
            find: r"^\[LoliHouse\]\s*".into(),
            replace: "".into(),
            use_regex: true,
            ..rule_ep
        };
        let re_rows = compute_batch_rename_preview(&items, &rule_re, &siblings).unwrap();
        assert_eq!(re_rows[0].new_name, "葬送的芙莉莲 - 01 [1080p].mkv");
    }

    #[tokio::test]
    async fn test_local_organize_dry_run_and_execute_protects_show_root_meta() {
        let tmp =
            std::env::temp_dir().join(format!("strmflow_fm_org_{}", uuid::Uuid::new_v4().simple()));
        let db_path = tmp.join("data").join("test.db");
        let media_root = tmp.join("media");
        let show = media_root.join("ShowA");
        let s1 = show.join("Season 1");
        let dead = media_root.join("DeadShow");
        let empty = media_root.join("EmptyFolder").join("SubEmpty");
        std::fs::create_dir_all(&s1).unwrap();
        std::fs::create_dir_all(&dead).unwrap();
        std::fs::create_dir_all(&empty).unwrap();

        let db = Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-org".into(),
            name: "Media".into(),
            path: media_root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        // Surviving media + show root poster (must be kept!)
        std::fs::write(s1.join("E01.strm"), "/mnt/ShowA/S01E01.mkv").unwrap();
        std::fs::write(show.join("tvshow.nfo"), "<tvshow/>").unwrap();
        // Orphan metadata in dead show (should be cleaned)
        std::fs::write(dead.join("E01.nfo"), "<episode/>").unwrap();
        // 0-byte empty file (should be cleaned)
        std::fs::write(media_root.join("broken.tmp"), b"").unwrap();

        let dry = organize_local_dir(
            &coord,
            &FmLocalOrganizeReq {
                root_path: media_root.to_string_lossy().to_string(),
                dry_run: true,
                clean_empty_dirs: true,
                clean_orphan_metas: true,
                clean_zero_files: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(dry.zero_files, 1);
        assert_eq!(dry.orphan_metas, 1);
        assert_eq!(dry.empty_dirs, 3); // SubEmpty, EmptyFolder, DeadShow (becomes empty after E01.nfo removed)
        assert!(dead.join("E01.nfo").exists());

        let exec = organize_local_dir(
            &coord,
            &FmLocalOrganizeReq {
                root_path: media_root.to_string_lossy().to_string(),
                dry_run: false,
                clean_empty_dirs: true,
                clean_orphan_metas: true,
                clean_zero_files: true,
            },
        )
        .await
        .unwrap();
        assert_eq!(exec.deleted_total, 5);
        assert!(show.join("tvshow.nfo").exists());
        assert!(s1.join("E01.strm").exists());
        assert!(!dead.exists());
        assert!(!media_root.join("EmptyFolder").exists());
        assert!(!media_root.join("broken.tmp").exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_protected_system_path_guard() {
        assert!(is_protected_system_path(Path::new("/")));
        assert!(is_protected_system_path(Path::new("/etc")));
        assert!(is_protected_system_path(Path::new("/etc/passwd")));
        assert!(is_protected_system_path(Path::new("/var/log/syslog")));
        assert!(is_protected_system_path(Path::new("/Media/../etc/passwd")));
        assert!(is_protected_system_path(Path::new("C:\\")));
        assert!(is_protected_system_path(Path::new(r"\\?\C:\")));
        assert!(is_protected_system_path(Path::new("//?/C:/")));
        assert!(is_protected_system_path(Path::new(r"\\?\D:")));
        assert!(!is_protected_system_path(Path::new("/Media/strm")));
        assert!(!is_protected_system_path(Path::new(r"\\?\C:\Media\strm")));

        // Windows verbatim prefix stripping & breadcrumbs normalization
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\?\C:\Media\strm"),
            r"C:\Media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str(r"\\?\UNC\nas\media\strm"),
            r"\\nas\media\strm"
        );
        assert_eq!(
            strip_windows_verbatim_prefix_str("//?/C:/Media/strm"),
            "C:/Media/strm"
        );
        let crumbs = build_local_breadcrumbs(Path::new(r"\\?\C:\Media\strm"));
        let crumb_paths: Vec<&str> = crumbs.iter().map(|c| c.path.as_str()).collect();
        assert_eq!(crumb_paths, vec!["C:/", "C:/Media", "C:/Media/strm"]);
    }

    #[tokio::test]
    async fn test_fm_sync_selected_dry_run_and_meta_conflict_policy() {
        let tmp = std::env::temp_dir().join(format!(
            "strmflow_fm_sync_{}",
            uuid::Uuid::new_v4().simple()
        ));
        let db_path = tmp.join("data").join("test.db");
        let mount_dir = tmp.join("mount");
        let out_dir = tmp.join("out");
        std::fs::create_dir_all(mount_dir.join("ShowA")).unwrap();
        std::fs::create_dir_all(out_dir.join("ShowA")).unwrap();

        // Mount source metadata & existing local metadata with different content & size
        std::fs::write(mount_dir.join("ShowA/E01.nfo"), "<cloud-new-nfo-v2/>").unwrap();
        std::fs::write(out_dir.join("ShowA/E01.nfo"), "<local-old/>").unwrap();

        let db = Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-mount".into(),
            name: "Mount".into(),
            path: mount_dir.to_string_lossy().to_string(),
        });
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "root-out".into(),
            name: "Out".into(),
            path: out_dir.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        db.upsert_account(&GoogleAccount {
            id: "acc1".into(),
            name: "test".into(),
            email: "t@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_drive(&DriveRecord {
            drive_id: "drv1".into(),
            account_id: "acc1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "anime".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 3,
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "dir-show".into(),
            drive_id: "drv1".into(),
            parent_id: "drv1".into(),
            name: "ShowA".into(),
            mime_type: "application/vnd.google-apps.folder".into(),
            is_dir: true,
            size: 0,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "vid-1".into(),
            drive_id: "drv1".into(),
            parent_id: "dir-show".into(),
            name: "E01.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 200 * 1024 * 1024,
            md5_checksum: String::new(),
            modified_time: 2000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "nfo-1".into(),
            drive_id: "drv1".into(),
            parent_id: "dir-show".into(),
            name: "E01.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 19,
            md5_checksum: String::new(),
            modified_time: 2000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();

        // 1) Dry-run with CloudOverwrite must NOT touch disk
        let dry = sync_selected_from_cloud(
            &coord,
            &FmSyncSelectedReq {
                drive_id: "drv1".into(),
                item_ids: vec!["dir-show".into()],
                task_id: String::new(),
                output_dir: out_dir.to_string_lossy().to_string(),
                local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
                dry_run: true,
                strm_mode: Some(StrmMode::Local),
                cloud_link_type: None,
                cloud_base_url: None,
                cloud_url_suffix: None,
                strm_strip_prefix: None,
                strm_exts: Some(".mkv".into()),
                min_video_size_mb: Some(10),
                exclude_keywords: None,
                skip_bdmv_fragments: Some(true),
                force_overwrite_strm: Some(false),
                download_missing_meta: Some(true),
                meta_download_source: Some(MetaDownloadSource::LocalMount),
                meta_exts: Some(".nfo".into()),
                conflict_policy: Some(MetaConflictPolicy::CloudOverwrite),
                upload_meta_whitelist: None,
                notify_emby: false,
                notify_rclone: false,
                concurrency: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(dry.strm_created, 1);
        assert_eq!(dry.meta_downloaded, 1);
        assert!(!out_dir.join("ShowA/E01.strm").exists());
        assert_eq!(
            std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
            "<local-old/>"
        );

        // 2) Real run with KeepLocal creates STRM but preserves local NFO
        let keep_res = sync_selected_from_cloud(
            &coord,
            &FmSyncSelectedReq {
                drive_id: "drv1".into(),
                item_ids: vec!["dir-show".into()],
                task_id: String::new(),
                output_dir: out_dir.to_string_lossy().to_string(),
                local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
                dry_run: false,
                strm_mode: Some(StrmMode::Local),
                cloud_link_type: None,
                cloud_base_url: None,
                cloud_url_suffix: None,
                strm_strip_prefix: None,
                strm_exts: Some(".mkv".into()),
                min_video_size_mb: Some(10),
                exclude_keywords: None,
                skip_bdmv_fragments: Some(true),
                force_overwrite_strm: Some(false),
                download_missing_meta: Some(true),
                meta_download_source: Some(MetaDownloadSource::LocalMount),
                meta_exts: Some(".nfo".into()),
                conflict_policy: Some(MetaConflictPolicy::KeepLocal),
                upload_meta_whitelist: None,
                notify_emby: false,
                notify_rclone: false,
                concurrency: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(keep_res.strm_created, 1);
        assert_eq!(keep_res.meta_downloaded, 0);
        assert!(out_dir.join("ShowA/E01.strm").exists());
        assert_eq!(
            std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
            "<local-old/>"
        );

        // 3) Real run with CloudOverwrite overwrites local NFO from mount
        let ov_res = sync_selected_from_cloud(
            &coord,
            &FmSyncSelectedReq {
                drive_id: "drv1".into(),
                item_ids: vec!["dir-show".into()],
                task_id: String::new(),
                output_dir: out_dir.to_string_lossy().to_string(),
                local_mount_root: Some(mount_dir.to_string_lossy().to_string()),
                dry_run: false,
                strm_mode: Some(StrmMode::Local),
                cloud_link_type: None,
                cloud_base_url: None,
                cloud_url_suffix: None,
                strm_strip_prefix: None,
                strm_exts: Some(".mkv".into()),
                min_video_size_mb: Some(10),
                exclude_keywords: None,
                skip_bdmv_fragments: Some(true),
                force_overwrite_strm: Some(false),
                download_missing_meta: Some(true),
                meta_download_source: Some(MetaDownloadSource::LocalMount),
                meta_exts: Some(".nfo".into()),
                conflict_policy: Some(MetaConflictPolicy::CloudOverwrite),
                upload_meta_whitelist: None,
                notify_emby: false,
                notify_rclone: false,
                concurrency: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(ov_res.meta_downloaded, 1);
        assert_eq!(
            std::fs::read_to_string(out_dir.join("ShowA/E01.nfo")).unwrap(),
            "<cloud-new-nfo-v2/>"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn test_local_confinement_helpers_symlink_escapes_and_strm_preview() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allowed_root = tmp.path().join("allowed");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(allowed_root.join("sub")).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let outside_secret = outside_dir.join("secret.txt");
        std::fs::write(&outside_secret, "TOP_SECRET").unwrap();
        let allowed_file = allowed_root.join("sub").join("movie.mkv");
        std::fs::write(&allowed_file, "fake-video").unwrap();
        let strm_outside = allowed_root.join("probe_outside.strm");
        std::fs::write(&strm_outside, outside_secret.to_string_lossy().as_bytes()).unwrap();
        let strm_inside = allowed_root.join("probe_inside.strm");
        std::fs::write(&strm_inside, allowed_file.to_string_lossy().as_bytes()).unwrap();

        let db_path = data_dir.join("strmflow.db");
        let db = Database::open(&db_path).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r1".into(),
            name: "Allowed".into(),
            path: allowed_root.to_string_lossy().to_string(),
        });
        // Attempting to smuggle data_dir or /etc into config must still be filtered out
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-bad-data".into(),
            name: "Data".into(),
            path: data_dir.to_string_lossy().to_string(),
        });
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-bad-sys".into(),
            name: "Etc".into(),
            path: "/etc".into(),
        });
        db.save_config(&cfg).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let roots = collect_allowed_local_roots(&coord).await.unwrap();
        let canon_allowed = canonicalize_clean(&allowed_root).unwrap();
        let canon_data = canonicalize_clean(&data_dir).unwrap();
        assert!(roots.contains(&canon_allowed));
        assert!(!roots.contains(&canon_data));
        assert!(!roots.iter().any(|r| is_protected_system_path(r)));

        // Valid existing and non-existent target paths succeed
        assert!(
            resolve_allowed_existing_path(&coord, &allowed_file.to_string_lossy())
                .await
                .is_ok()
        );
        assert!(resolve_allowed_target_path(
            &coord,
            &allowed_root.join("new_dir/a.txt").to_string_lossy()
        )
        .await
        .is_ok());

        // Outside path, data_dir, and `..` traversal are rejected
        assert!(
            resolve_allowed_existing_path(&coord, &outside_secret.to_string_lossy())
                .await
                .is_err()
        );
        assert!(
            resolve_allowed_existing_path(&coord, &db_path.to_string_lossy())
                .await
                .is_err()
        );
        let traversal = format!("{}/../outside/secret.txt", allowed_root.display());
        assert!(resolve_allowed_existing_path(&coord, &traversal)
            .await
            .is_err());
        let non_exist_traversal = format!(
            "{}/nonexistent/../../outside/new.txt",
            allowed_root.display()
        );
        assert!(resolve_allowed_target_path(&coord, &non_exist_traversal)
            .await
            .is_err());

        // `.strm` preview must NOT probe files outside allowed roots
        let prev_out = preview_file(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: strm_outside.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(prev_out.strm_target_exists, None);

        // `.strm` preview DOES check existence for targets inside allowed roots
        let prev_in = preview_file(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: strm_inside.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(prev_in.strm_target_exists, Some(true));

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let evil_file_link = allowed_root.join("evil_secret.txt");
            symlink(&outside_secret, &evil_file_link).unwrap();
            let evil_dir_link = allowed_root.join("sub").join("evil_dir");
            symlink(&outside_dir, &evil_dir_link).unwrap();
            let dangling_link = allowed_root.join("dangling.txt");
            symlink(outside_dir.join("will_be_created.txt"), &dangling_link).unwrap();

            // Direct symlink escapes and dangling symlinks rejected
            assert!(
                resolve_allowed_existing_path(&coord, &evil_file_link.to_string_lossy())
                    .await
                    .is_err()
            );
            assert!(
                resolve_allowed_target_path(&coord, &dangling_link.to_string_lossy())
                    .await
                    .is_err()
            );

            // search_files skips escaping symlinks
            let search = search_files(
                &coord,
                &FmSearchQuery {
                    medium: "local".into(),
                    drive_id: String::new(),
                    root_path: allowed_root.to_string_lossy().to_string(),
                    q: "secret".into(),
                    kind: "all".into(),
                    limit: 50,
                },
            )
            .await
            .unwrap();
            assert!(search.entries.is_empty());

            // copy_local_recursive rejects directory containing escaping symlink
            let copy_dst = allowed_root.join("copy_dst");
            std::fs::create_dir_all(&copy_dst).unwrap();
            let copy_res = transfer_items(
                &coord,
                &FmTransferReq {
                    src_medium: "local".into(),
                    src_drive_id: String::new(),
                    item_ids: vec![allowed_root.join("sub").to_string_lossy().to_string()],
                    dst_medium: "local".into(),
                    dst_drive_id: String::new(),
                    dst_folder_id: String::new(),
                    dst_path: copy_dst.to_string_lossy().to_string(),
                    delete_source: false,
                },
                false,
            )
            .await;
            assert!(copy_res.is_err());

            // delete_items rejects deleting escaping symlink or directory containing escaping symlink
            let del_link = delete_items(
                &coord,
                &FmDeleteReq {
                    medium: "local".into(),
                    drive_id: String::new(),
                    item_ids: vec![evil_file_link.to_string_lossy().to_string()],
                },
            )
            .await;
            assert!(del_link.is_err());
            assert!(outside_secret.exists());

            let del_dir = delete_items(
                &coord,
                &FmDeleteReq {
                    medium: "local".into(),
                    drive_id: String::new(),
                    item_ids: vec![allowed_root.join("sub").to_string_lossy().to_string()],
                },
            )
            .await;
            assert!(del_dir.is_err());
            assert!(outside_secret.exists());

            // organize_local_dir refuses to follow or delete escaping symlinks
            let org_res = organize_local_dir(
                &coord,
                &FmLocalOrganizeReq {
                    root_path: allowed_root.to_string_lossy().to_string(),
                    dry_run: false,
                    clean_empty_dirs: true,
                    clean_orphan_metas: true,
                    clean_zero_files: true,
                },
            )
            .await
            .unwrap();
            assert!(!org_res.errors.is_empty());
            assert!(outside_secret.exists());
        }
    }

    #[tokio::test]
    async fn test_operator_allowlist_and_nonexistent_configured_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allow_base = tmp.path().join("allowed_base");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allow_base).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        // Configured task STRM output directory does not yet exist on disk
        let new_task_strm = allow_base.join("strm_not_created_yet").join("Anime");
        let new_default_strm = allow_base.join("default_not_created_yet");

        let db = Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-outside".into(),
            name: "SmuggledOutside".into(),
            path: outside_dir.to_string_lossy().to_string(),
        });
        cfg.strm_defaults.default_strm_output_root = new_default_strm.to_string_lossy().to_string();
        db.save_config(&cfg).await.unwrap();

        let task = SyncTask {
            id: "task-initial".into(),
            name: "InitialSync".into(),
            enabled: true,
            drive_id: "drv-1".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv-1".into(),
            local_mount_root: outside_dir.to_string_lossy().to_string(),
            strm_output_dir: new_task_strm.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 0,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher)
            .with_allowed_local_roots(vec![allow_base.clone()]);

        let roots = collect_allowed_local_roots(&coord).await.unwrap();
        let canon_outside = canonicalize_clean(&outside_dir).unwrap();
        let canon_base = canonicalize_clean(&allow_base).unwrap();
        let expected_task_strm = canon_base.join("strm_not_created_yet").join("Anime");
        let expected_default_strm = canon_base.join("default_not_created_yet");

        // Smuggled outside roots (from file_manager_roots and task.local_mount_root) MUST be excluded
        assert!(!roots.contains(&canon_outside));
        // Non-existent configured strm_output_dir and default_strm_output_root under allow_base MUST be preserved
        assert!(roots.contains(&expected_task_strm));
        assert!(roots.contains(&expected_default_strm));

        // Target resolution for initial sync / compare-strm inside non-existent configured root MUST succeed
        assert!(
            resolve_allowed_target_path(&coord, &new_task_strm.to_string_lossy())
                .await
                .is_ok()
        );
        assert!(resolve_allowed_target_path(
            &coord,
            &new_task_strm.join("Show/S01E01.strm").to_string_lossy()
        )
        .await
        .is_ok());
        // Sibling outside the configured non-existent root is still rejected
        assert!(resolve_allowed_target_path(
            &coord,
            &allow_base
                .join("unconfigured_other/a.strm")
                .to_string_lossy()
        )
        .await
        .is_err());
        // Outside dir is rejected
        assert!(
            resolve_allowed_existing_path(&coord, &outside_dir.to_string_lossy())
                .await
                .is_err()
        );
    }

    #[tokio::test]
    async fn test_describe_drive_carrier_masks_account_email() {
        let tmp = std::env::temp_dir().join(format!(
            "strmflow_fm_mask_email_{}",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::create_dir_all(&tmp).unwrap();
        let db = Database::open(&tmp.join("test.db")).unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let drive = DriveRecord {
            drive_id: "drv-email-1".into(),
            account_id: "acc-1".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Media Drive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: String::new(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
        };
        let acc = GoogleAccount {
            id: "acc-1".into(),
            name: "Primary".into(),
            email: "alice.example99@gmail.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rtok".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            oauth_scopes: String::new(),
            created_at: chrono::Utc::now(),
        };

        let meta = describe_drive_carrier(&coord, &drive, Some(&acc)).await;
        assert_eq!(meta.account_email, "ali***99@gmail.com");
        assert!(!meta.account_email.contains("alice.example99"));

        let unbound = describe_drive_carrier(&coord, &drive, None).await;
        assert!(unbound.account_email.is_empty());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_join_rel_path_rejects_traversal_and_enforces_containment() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("out");
        std::fs::create_dir_all(&base).unwrap();

        for bad in [
            r"..\canary.mkv",
            "../canary.mkv",
            "..",
            ".",
            "a/../../b.mkv",
            "/etc/passwd",
            "bad\0.nfo",
        ] {
            assert!(
                join_rel_path(&base, bad).is_err(),
                "join_rel_path must reject '{}'",
                bad
            );
        }

        let ok = join_rel_path(&base, "ShowA/Season 1/E01.nfo").unwrap();
        assert_eq!(ok, base.join("ShowA").join("Season 1").join("E01.nfo"));
    }

    #[tokio::test]
    async fn test_fm_sync_and_transfer_items_contain_traversal_drive_nodes() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let strm_parent = tmp.path().join("strm_out");
        let strm_sub = strm_parent.join("sub");
        let dl_parent = tmp.path().join("dl_out");
        let dl_sub = dl_parent.join("sub");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&strm_sub).unwrap();
        std::fs::create_dir_all(&dl_sub).unwrap();

        let db = Database::open(&data_dir.join("fm_sec.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-strm".into(),
            name: "StrmSub".into(),
            path: strm_sub.to_string_lossy().to_string(),
        });
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-dl".into(),
            name: "DlSub".into(),
            path: dl_sub.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        let acc = GoogleAccount {
            id: "acc-sec".into(),
            name: "SecAcc".into(),
            email: "sec@local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: chrono::Utc::now(),
        };
        db.upsert_account(&acc).await.unwrap();

        let drive = DriveRecord {
            drive_id: "drv-sec".into(),
            account_id: "acc-sec".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "SecDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 3,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        db.upsert_drive(&drive).await.unwrap();

        let nodes = vec![
            CloudNode {
                id: "node-bs".into(),
                drive_id: "drv-sec".into(),
                parent_id: "drv-sec".into(),
                name: r"..\canary_escape_bs.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 50 * 1024 * 1024,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "dir-dd".into(),
                drive_id: "drv-sec".into(),
                parent_id: "drv-sec".into(),
                name: "..".into(),
                mime_type: "application/vnd.google-apps.folder".into(),
                is_dir: true,
                size: 0,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
            CloudNode {
                id: "node-dd".into(),
                drive_id: "drv-sec".into(),
                parent_id: "dir-dd".into(),
                name: "canary_escape_dd.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 50 * 1024 * 1024,
                md5_checksum: String::new(),
                modified_time: 1000,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            },
        ];
        db.replace_drive_tree(&drive, &nodes).await.unwrap();

        // 1) sync_selected must never write outside strm_out/sub
        let sync_res = sync_selected_from_cloud(
            &coord,
            &FmSyncSelectedReq {
                drive_id: "drv-sec".into(),
                item_ids: vec!["node-bs".into(), "node-dd".into()],
                task_id: String::new(),
                output_dir: strm_sub.to_string_lossy().to_string(),
                local_mount_root: None,
                dry_run: false,
                strm_mode: Some(StrmMode::Local),
                cloud_link_type: None,
                cloud_base_url: None,
                cloud_url_suffix: None,
                strm_strip_prefix: None,
                strm_exts: Some(".mkv".into()),
                min_video_size_mb: Some(0),
                exclude_keywords: None,
                skip_bdmv_fragments: Some(true),
                force_overwrite_strm: Some(false),
                download_missing_meta: Some(false),
                meta_download_source: None,
                meta_exts: Some(".nfo".into()),
                conflict_policy: None,
                upload_meta_whitelist: None,
                notify_emby: false,
                notify_rclone: false,
                concurrency: None,
            },
        )
        .await
        .unwrap();

        assert!(
            !strm_parent.join("canary_escape_bs.strm").exists(),
            "backslash traversal must not escape strm_out/sub"
        );
        assert!(
            !strm_parent.join("canary_escape_dd.strm").exists(),
            "dotdot folder traversal must not escape strm_out/sub"
        );
        assert_eq!(sync_res.strm_created, 2);
        assert!(strm_sub.join("..\u{FF3C}canary_escape_bs.strm").exists());
        assert!(strm_sub
            .join("\u{FF0E}\u{FF0E}")
            .join("canary_escape_dd.strm")
            .exists());

        // 2) transfer_items with a symlink trap inside dl_sub must reject and increment failed
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let outside = tmp.path().join("outside_dl");
            std::fs::create_dir_all(&outside).unwrap();
            symlink(&outside, dl_sub.join("\u{FF0E}\u{FF0E}")).unwrap();

            let xfer = transfer_items(
                &coord,
                &FmTransferReq {
                    src_medium: "gdrive".into(),
                    src_drive_id: "drv-sec".into(),
                    dst_medium: "local".into(),
                    dst_drive_id: String::new(),
                    dst_folder_id: String::new(),
                    dst_path: dl_sub.to_string_lossy().to_string(),
                    item_ids: vec!["dir-dd".into()],
                    delete_source: false,
                },
                false,
            )
            .await
            .unwrap();
            assert!(
                xfer.failed >= 1,
                "transfer_items must reject symlink escape and increment failed"
            );
            assert!(
                !outside.join("canary_escape_dd.mkv").exists(),
                "transfer_items must never write outside dst_dir"
            );
            assert!(!dl_parent.join("canary_escape_dd.mkv").exists());
        }
    }

    #[test]
    fn test_validate_single_name_rejects_separators_traversal_and_empty() {
        assert_eq!(validate_single_name("Movie.mkv").unwrap(), "Movie.mkv");
        assert_eq!(validate_single_name("  Season 1  ").unwrap(), "Season 1");
        for bad in ["", "   ", ".", "..", "a/b", "a\\b", "../etc", "bad\0name"] {
            assert!(
                validate_single_name(bad).is_err(),
                "validate_single_name must reject '{}'",
                bad
            );
        }
    }

    #[tokio::test]
    async fn test_local_transfer_items_rejects_collisions_without_overwriting() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root = tmp.path().join("media");
        let src_dir = root.join("src");
        let dst_dir = root.join("dst");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&src_dir).unwrap();
        std::fs::create_dir_all(&dst_dir).unwrap();

        let src_file = src_dir.join("ep01.mkv");
        let dst_file = dst_dir.join("ep01.mkv");
        std::fs::write(&src_file, "NEW_CONTENT").unwrap();
        std::fs::write(&dst_file, "ORIGINAL_CONTENT").unwrap();

        let db = Database::open(&data_dir.join("collision.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-media".into(),
            name: "Media".into(),
            path: root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let req = FmTransferReq {
            src_medium: "local".into(),
            src_drive_id: String::new(),
            item_ids: vec![src_file.to_string_lossy().to_string()],
            dst_medium: "local".into(),
            dst_drive_id: String::new(),
            dst_folder_id: String::new(),
            dst_path: dst_dir.to_string_lossy().to_string(),
            delete_source: false,
        };

        // Copy collision must fail and preserve both files
        let copy_res = transfer_items(&coord, &req, false).await.unwrap();
        assert_eq!(copy_res.succeeded, 0);
        assert_eq!(copy_res.failed, 1);
        assert_eq!(
            std::fs::read_to_string(&dst_file).unwrap(),
            "ORIGINAL_CONTENT"
        );
        assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "NEW_CONTENT");

        // Move collision must fail and preserve both files
        let move_res = transfer_items(&coord, &req, true).await.unwrap();
        assert_eq!(move_res.succeeded, 0);
        assert_eq!(move_res.failed, 1);
        assert_eq!(
            std::fs::read_to_string(&dst_file).unwrap(),
            "ORIGINAL_CONTENT"
        );
        assert_eq!(std::fs::read_to_string(&src_file).unwrap(), "NEW_CONTENT");

        // Broken symlink at destination must also be treated as a collision (via symlink_metadata)
        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;
            let src_link_test = src_dir.join("broken_target.mkv");
            std::fs::write(&src_link_test, "SRC_DATA").unwrap();
            let dst_broken_link = dst_dir.join("broken_target.mkv");
            symlink(root.join("nonexistent_file.mkv"), &dst_broken_link).unwrap();

            let req_link = FmTransferReq {
                item_ids: vec![src_link_test.to_string_lossy().to_string()],
                ..req.clone()
            };
            let res_link = transfer_items(&coord, &req_link, false).await;
            assert!(
                res_link.is_err(),
                "transfer_items must reject broken symlink at destination"
            );
            assert!(std::fs::symlink_metadata(&dst_broken_link)
                .unwrap()
                .file_type()
                .is_symlink());
        }
    }

    #[tokio::test]
    async fn test_local_batch_rename_rolls_back_temp_files_on_phase_two_collision() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();

        let src_a = root.join("a.mkv");
        let existing_b = root.join("b.mkv");
        std::fs::write(&src_a, "FILE_A").unwrap();
        std::fs::write(&existing_b, "FILE_B").unwrap();

        let db = Database::open(&data_dir.join("rollback.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-media".into(),
            name: "Media".into(),
            path: root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        // Phase 1 renames a.mkv -> .__sf_tmp_*, phase 2 collides with existing b.mkv and must roll back
        let res = execute_batch_rename(
            &coord,
            &FmBatchRenameExecuteReq {
                medium: "local".into(),
                drive_id: String::new(),
                items: vec![FmBatchRenamePreviewRow {
                    id: src_a.to_string_lossy().to_string(),
                    old_name: "a.mkv".into(),
                    new_name: "b.mkv".into(),
                    changed: true,
                    conflict: None,
                }],
            },
        )
        .await
        .unwrap();

        assert_eq!(res.succeeded, 0);
        assert_eq!(res.failed, 1);
        assert!(
            src_a.exists(),
            "a.mkv must be rolled back to its original path"
        );
        assert_eq!(std::fs::read_to_string(&src_a).unwrap(), "FILE_A");
        assert_eq!(std::fs::read_to_string(&existing_b).unwrap(), "FILE_B");

        let leftover_tmps: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with(".__sf_tmp_"))
            .collect();
        assert!(
            leftover_tmps.is_empty(),
            "no .__sf_tmp_* temp files may remain after rollback, found: {:?}",
            leftover_tmps
        );
    }

    #[tokio::test]
    async fn test_cloud_write_paths_enforce_read_only_lock_and_writable_pool() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root).unwrap();
        let local_file = root.join("upload.nfo");
        std::fs::write(&local_file, "<movie/>").unwrap();

        let db = Database::open(&data_dir.join("ro_lock.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r-media".into(),
            name: "Media".into(),
            path: root.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();

        let ro_acc = GoogleAccount {
            id: "acc-ro".into(),
            name: "ReadOnly".into(),
            email: "ro@local".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: true,
            created_at: chrono::Utc::now(),
        };
        let rw_acc = GoogleAccount {
            id: "acc-rw".into(),
            name: "Writable".into(),
            email: "rw@local".into(),
            read_only_lock: false,
            ..ro_acc.clone()
        };
        db.upsert_account(&ro_acc).await.unwrap();
        db.upsert_account(&rw_acc).await.unwrap();

        let ro_drive = DriveRecord {
            drive_id: "drv-ro".into(),
            account_id: "acc-ro".into(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "LockedDrive".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        };
        let rw_drive = DriveRecord {
            drive_id: "drv-rw".into(),
            account_id: "acc-rw".into(),
            drive_name: "WritableDrive".into(),
            ..ro_drive.clone()
        };
        db.upsert_drive(&ro_drive).await.unwrap();
        db.upsert_drive(&rw_drive).await.unwrap();

        let node = CloudNode {
            id: "node-1".into(),
            drive_id: "drv-ro".into(),
            parent_id: "drv-ro".into(),
            name: "movie.nfo".into(),
            mime_type: "text/plain".into(),
            is_dir: false,
            size: 16,
            md5_checksum: String::new(),
            modified_time: 1000,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        db.replace_drive_tree(&ro_drive, &[node]).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);

        // 1) Cloud mkdir
        let err = mkdir(
            &coord,
            &FmMkdirReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                parent_id: "drv-ro".into(),
                parent_path: String::new(),
                name: "NewDir".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(is_access_denied_error(&err.to_string()), "mkdir: {}", err);

        // 2) Cloud rename_item
        let err = rename_item(
            &coord,
            &FmRenameReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                item_id: "node-1".into(),
                new_name: "renamed.nfo".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(is_access_denied_error(&err.to_string()), "rename: {}", err);

        // 3) Cloud execute_batch_rename
        let err = execute_batch_rename(
            &coord,
            &FmBatchRenameExecuteReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                items: vec![FmBatchRenamePreviewRow {
                    id: "node-1".into(),
                    old_name: "movie.nfo".into(),
                    new_name: "movie2.nfo".into(),
                    changed: true,
                    conflict: None,
                }],
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "batch_rename: {}",
            err
        );

        // 4) Cloud delete_items
        let err = delete_items(
            &coord,
            &FmDeleteReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                item_ids: vec!["node-1".into()],
            },
        )
        .await
        .unwrap_err();
        assert!(is_access_denied_error(&err.to_string()), "delete: {}", err);

        // 5) GDrive -> GDrive copy & move (to locked drive)
        let g2g_req = FmTransferReq {
            src_medium: "gdrive".into(),
            src_drive_id: "drv-ro".into(),
            item_ids: vec!["node-1".into()],
            dst_medium: "gdrive".into(),
            dst_drive_id: "drv-ro".into(),
            dst_folder_id: "drv-ro".into(),
            dst_path: String::new(),
            delete_source: false,
        };
        let err = transfer_items(&coord, &g2g_req, false).await.unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "g2g copy: {}",
            err
        );
        let err = transfer_items(&coord, &g2g_req, true).await.unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "g2g move: {}",
            err
        );

        // 6) Cross-drive move from locked source drive to writable destination drive
        let cross_move_req = FmTransferReq {
            dst_drive_id: "drv-rw".into(),
            dst_folder_id: "drv-rw".into(),
            ..g2g_req.clone()
        };
        let err = transfer_items(&coord, &cross_move_req, true)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "cross-drive move from locked source: {}",
            err
        );

        // 6b) Cross-drive move/delete_source with empty src_drive_id must be rejected
        let empty_src_req = FmTransferReq {
            src_drive_id: String::new(),
            dst_drive_id: "drv-rw".into(),
            dst_folder_id: "drv-rw".into(),
            delete_source: true,
            ..g2g_req.clone()
        };
        let err = transfer_items(&coord, &empty_src_req, true)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "empty src_drive_id move must be rejected: {}",
            err
        );
        let err = transfer_items(&coord, &empty_src_req, false)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "empty src_drive_id delete_source must be rejected: {}",
            err
        );

        // 6c) Spoofed src_drive_id="drv-rw" targeting node-1 (owned by drv-ro) must be rejected
        let spoofed_src_req = FmTransferReq {
            src_drive_id: "drv-rw".into(),
            dst_drive_id: "drv-rw".into(),
            dst_folder_id: "drv-rw".into(),
            delete_source: true,
            ..g2g_req.clone()
        };
        let err = transfer_items(&coord, &spoofed_src_req, true)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "spoofed src_drive_id move must be rejected: {}",
            err
        );
        let err = transfer_items(&coord, &spoofed_src_req, false)
            .await
            .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "spoofed src_drive_id delete_source must be rejected: {}",
            err
        );

        // 7) Cloud save_file_content
        let err = save_file_content(
            &coord,
            &FmSaveContentReq {
                medium: "gdrive".into(),
                drive_id: "drv-ro".into(),
                item_id: "node-1".into(),
                content: "edited".into(),
            },
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "save_content: {}",
            err
        );

        // 8) Local -> GDrive upload to locked drive
        let err = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![local_file.to_string_lossy().to_string()],
                dst_medium: "gdrive".into(),
                dst_drive_id: "drv-ro".into(),
                dst_folder_id: "drv-ro".into(),
                dst_path: String::new(),
                delete_source: false,
            },
            false,
        )
        .await
        .unwrap_err();
        assert!(
            is_access_denied_error(&err.to_string()),
            "local->gdrive: {}",
            err
        );

        // 9) Binding a pool with a writable account allows resolve_drive_writable_pool_or_err to succeed
        db.upsert_pool(&AccountPool {
            id: "pool-rw".into(),
            name: "WritablePool".into(),
            description: String::new(),
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 4,
            cooldown_base_secs: 15,
            account_ids: vec!["acc-ro".into(), "acc-rw".into()],
            created_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
        let mut pooled_drive = ro_drive.clone();
        pooled_drive.pool_id = "pool-rw".into();
        let (accts, _, _, _) =
            resolve_drive_writable_pool_or_err(&coord, &pooled_drive, &ro_acc, true, "test")
                .await
                .unwrap();
        assert_eq!(accts.len(), 1);
        assert_eq!(accts[0].id, "acc-rw");
    }

    #[tokio::test]
    async fn storage_media_reports_exists_and_init_local_root_creates_missing_root() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let missing_root = tmp.path().join("fresh_strm_output");
        std::fs::create_dir_all(&data_dir).unwrap();

        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.strm_defaults.default_strm_output_root = missing_root.to_string_lossy().to_string();
        db.save_config(&cfg).await.unwrap();

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);
        let media = list_storage_media(&coord).await.unwrap();
        let default_strm = media
            .iter()
            .find(|m| m.id == "default-strm")
            .expect("default-strm medium should exist in list");
        assert!(
            !default_strm.exists,
            "missing default STRM root must report exists = false"
        );

        let created = init_local_root(&coord, &default_strm.root_path)
            .await
            .unwrap();
        assert!(!created.is_empty());
        assert!(missing_root.exists() && missing_root.is_dir());

        let media_after = list_storage_media(&coord).await.unwrap();
        let default_strm_after = media_after
            .iter()
            .find(|m| m.id == "default-strm")
            .expect("default-strm medium should exist after init");
        assert!(
            default_strm_after.exists,
            "initialized default STRM root must report exists = true"
        );

        // Unconfigured paths must be rejected
        let unconfigured = tmp.path().join("unconfigured_dir");
        let err = init_local_root(&coord, &unconfigured.to_string_lossy())
            .await
            .unwrap_err();
        assert!(err.to_string().contains(ACCESS_DENIED_PREFIX));
        assert!(!unconfigured.exists());
    }

    #[test]
    fn test_strip_trailing_separators_preserves_roots_and_detects_trailing_slash_symlinks() {
        assert_eq!(
            strip_trailing_separators(Path::new("/")),
            PathBuf::from("/")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("///")),
            PathBuf::from("/")
        );
        assert_eq!(
            strip_trailing_separators(Path::new(r"C:\")),
            PathBuf::from(r"C:\")
        );
        assert_eq!(
            strip_trailing_separators(Path::new(r"C:\\\")),
            PathBuf::from(r"C:\")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("C:/")),
            PathBuf::from("C:/")
        );
        assert_eq!(
            strip_trailing_separators(Path::new(r"\\?\C:\")),
            PathBuf::from(r"\\?\C:\")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("/allowed/link_in/")),
            PathBuf::from("/allowed/link_in")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("/allowed/link_in///")),
            PathBuf::from("/allowed/link_in")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("/allowed/link_in/.")),
            PathBuf::from("/allowed/link_in")
        );
        assert_eq!(
            strip_trailing_separators(Path::new("./logs/")),
            PathBuf::from("./logs")
        );
        assert_eq!(
            strip_trailing_separators(Path::new(".")),
            PathBuf::from(".")
        );
        assert_eq!(strip_trailing_separators(Path::new("")), PathBuf::from(""));

        #[cfg(unix)]
        {
            let tmp = tempfile::tempdir().unwrap();
            let real_dir = tmp.path().join("real_dir");
            let link_dir = tmp.path().join("link_in");
            std::fs::create_dir_all(&real_dir).unwrap();
            std::os::unix::fs::symlink(&real_dir, &link_dir).unwrap();

            let with_slash = PathBuf::from(format!("{}/", link_dir.display()));
            let with_dot = PathBuf::from(format!("{}/.", link_dir.display()));
            assert!(is_direct_symlink(&link_dir));
            assert!(
                is_direct_symlink(&with_slash),
                "trailing slash must not bypass symlink detection on POSIX"
            );
            assert!(
                is_direct_symlink(&with_dot),
                "trailing /. must not bypass symlink detection on POSIX"
            );
            assert!(!is_direct_symlink(&real_dir));
        }
    }

    #[tokio::test]
    async fn test_preview_file_bounds_oversized_local_text_and_sets_editable() {
        const MAX_TEXT_BYTES: usize = 2 * 1024 * 1024;
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root_dir = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root_dir).unwrap();

        let big_file = root_dir.join("huge.log");
        let mut big_data = vec![b'A'; MAX_TEXT_BYTES];
        big_data.extend_from_slice(&vec![b'B'; 4096]);
        std::fs::write(&big_file, &big_data).unwrap();

        let small_file = root_dir.join("small.txt");
        std::fs::write(&small_file, b"hello strmflow").unwrap();

        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r1".into(),
            name: "Media".into(),
            path: root_dir.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let big_resp = preview_file(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: big_file.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(big_resp.preview_kind, "text");
        assert_eq!(big_resp.size, big_data.len() as i64);
        assert_eq!(big_resp.content.len(), MAX_TEXT_BYTES);
        assert!(
            !big_resp.editable,
            "oversized text file must not be editable"
        );
        assert!(big_resp.content.bytes().all(|b| b == b'A'));

        let small_resp = preview_file(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: small_file.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(small_resp.preview_kind, "text");
        assert_eq!(small_resp.content, "hello strmflow");
        assert!(small_resp.editable, "small text file must be editable");
    }

    #[tokio::test]
    async fn test_open_raw_stream_local_streaming_and_32mb_limit() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root_dir = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root_dir).unwrap();

        // 200 KiB PNG file (> 3x 64 KiB stream chunks)
        let img_path = root_dir.join("poster.png");
        let img_bytes: Vec<u8> = (0..(200 * 1024)).map(|i| (i % 251) as u8).collect();
        std::fs::write(&img_path, &img_bytes).unwrap();

        // Sparse > 32 MB file to verify limit enforcement without allocating 32 MB in RAM
        let huge_path = root_dir.join("oversized.jpg");
        let huge_f = std::fs::File::create(&huge_path).unwrap();
        huge_f.set_len(32 * 1024 * 1024 + 1).unwrap();

        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r1".into(),
            name: "Media".into(),
            path: root_dir.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let (body, ctype) = open_raw_stream(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: img_path.to_string_lossy().to_string(),
            },
        )
        .await
        .unwrap();
        assert_eq!(ctype, "image/png");
        let collected = axum::body::to_bytes(body, 1024 * 1024).await.unwrap();
        assert_eq!(collected.as_ref(), img_bytes.as_slice());

        let err = open_raw_stream(
            &coord,
            &FmPreviewQuery {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: huge_path.to_string_lossy().to_string(),
            },
        )
        .await
        .expect_err("files over 32MB must be rejected");
        assert!(err.to_string().contains("32MB"));
    }

    #[tokio::test]
    async fn test_local_filemanager_async_ops_offloaded_end_to_end() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let root_dir = tmp.path().join("media");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&root_dir).unwrap();

        let db = crate::db::Database::open(&data_dir.join("strmflow.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.file_manager_roots.push(FileManagerRoot {
            id: "r1".into(),
            name: "Media".into(),
            path: root_dir.to_string_lossy().to_string(),
        });
        db.save_config(&cfg).await.unwrap();
        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 4.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        // 1. mkdir
        let sub = mkdir(
            &coord,
            &FmMkdirReq {
                medium: "local".into(),
                drive_id: String::new(),
                parent_id: String::new(),
                parent_path: root_dir.to_string_lossy().to_string(),
                name: "sub".into(),
            },
        )
        .await
        .unwrap();
        assert!(sub.is_dir);

        // 2. save_file_content
        let note_path = root_dir.join("note.txt");
        save_file_content(
            &coord,
            &FmSaveContentReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: note_path.to_string_lossy().to_string(),
                content: "hello async world".into(),
            },
        )
        .await
        .unwrap();
        assert_eq!(
            std::fs::read_to_string(&note_path).unwrap(),
            "hello async world"
        );

        // 3. list_directory
        let listed = list_directory(
            &coord,
            &FmListQuery {
                medium: "local".into(),
                drive_id: String::new(),
                folder_id: String::new(),
                path: root_dir.to_string_lossy().to_string(),
                live: false,
            },
        )
        .await
        .unwrap();
        assert_eq!(listed.entries.len(), 2);

        // 4. rename_item
        rename_item(
            &coord,
            &FmRenameReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_id: note_path.to_string_lossy().to_string(),
                new_name: "renamed.txt".into(),
            },
        )
        .await
        .unwrap();
        let renamed_path = root_dir.join("renamed.txt");
        assert!(renamed_path.exists());

        // 5. transfer_items (local copy into sub/)
        let copy_res = transfer_items(
            &coord,
            &FmTransferReq {
                src_medium: "local".into(),
                src_drive_id: String::new(),
                item_ids: vec![renamed_path.to_string_lossy().to_string()],
                dst_medium: "local".into(),
                dst_drive_id: String::new(),
                dst_folder_id: String::new(),
                dst_path: root_dir.join("sub").to_string_lossy().to_string(),
                delete_source: false,
            },
            false,
        )
        .await
        .unwrap();
        assert_eq!(copy_res.succeeded, 1);
        assert!(root_dir.join("sub").join("renamed.txt").exists());

        // 6. delete_items
        let del_res = delete_items(
            &coord,
            &FmDeleteReq {
                medium: "local".into(),
                drive_id: String::new(),
                item_ids: vec![
                    renamed_path.to_string_lossy().to_string(),
                    root_dir.join("sub").to_string_lossy().to_string(),
                ],
            },
        )
        .await
        .unwrap();
        assert_eq!(del_res.succeeded, 2);
        assert!(!renamed_path.exists());
        assert!(!root_dir.join("sub").exists());
    }

    #[tokio::test]
    async fn test_copy_cloud_folder_recursive_pooled_level_parallel_and_bounded() {
        use axum::{
            extract::Path as AxumPath,
            http::{HeaderMap, StatusCode},
            routing::post,
            Json, Router,
        };
        use parking_lot::Mutex;
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::time::{Duration, Instant};

        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("fm_pool_copy.db")).unwrap();

        let make_acc = |id: &str, read_only: bool| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: read_only,
            created_at: chrono::Utc::now(),
        };

        let acc_primary = make_acc("acc_primary", true); // read-only primary; pool accounts should be used
        let acc_w1 = make_acc("acc_w1", false);
        let acc_w2 = make_acc("acc_w2", false);
        db.upsert_account(&acc_primary).await.unwrap();
        db.upsert_account(&acc_w1).await.unwrap();
        db.upsert_account(&acc_w2).await.unwrap();

        let pool = AccountPool {
            id: "pool_copy_w".into(),
            name: "CopyWritePool".into(),
            description: String::new(),
            account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
            strategy: PoolScheduleStrategy::LeastInflight,
            max_concurrency: 8,
            cooldown_base_secs: 5,
            created_at: chrono::Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let dst_drive = DriveRecord {
            drive_id: "drv_dst".into(),
            drive_name: "DstDrive".into(),
            account_id: acc_primary.id.clone(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        };
        db.upsert_drive(&dst_drive).await.unwrap();

        // Seed 3-level source tree in SQLite: root -> 8 level-1 dirs -> 8 level-2 dirs -> 16 files.
        let src_root = CloudNode {
            id: "src_root".into(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: "MediaPack".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
        db.upsert_node(&src_root).await.unwrap();

        for i in 0..8usize {
            let l1_id = format!("src_l1_{}", i);
            db.upsert_node(&CloudNode {
                id: l1_id.clone(),
                drive_id: "drv_src".into(),
                parent_id: src_root.id.clone(),
                name: format!("Show_{}", i),
                is_dir: true,
                size: 0,
                mime_type: "application/vnd.google-apps.folder".into(),
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            })
            .await
            .unwrap();

            let l2_id = format!("src_l2_{}", i);
            db.upsert_node(&CloudNode {
                id: l2_id.clone(),
                drive_id: "drv_src".into(),
                parent_id: l1_id,
                name: "Season 1".into(),
                is_dir: true,
                size: 0,
                mime_type: "application/vnd.google-apps.folder".into(),
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            })
            .await
            .unwrap();

            for j in 0..2usize {
                db.upsert_node(&CloudNode {
                    id: format!("src_f_{}_{}", i, j),
                    drive_id: "drv_src".into(),
                    parent_id: l2_id.clone(),
                    name: format!("E{:02}.mkv", j + 1),
                    is_dir: false,
                    size: 1024,
                    mime_type: "video/x-matroska".into(),
                    md5_checksum: String::new(),
                    modified_time: 0,
                    trashed: false,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                })
                .await
                .unwrap();
            }
        }

        // Mock Google Drive API tracking concurrency, parent-before-child ordering, and account distribution.
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_in_flight = Arc::new(AtomicUsize::new(0));
        let next_id = Arc::new(AtomicUsize::new(1));
        let created_ids = Arc::new(Mutex::new(HashSet::from(["dst_parent".to_string()])));
        let parent_order_violations = Arc::new(AtomicUsize::new(0));
        let seen_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));

        let app = Router::new()
            .route(
                "/files",
                post({
                    let cur = in_flight.clone();
                    let mx = max_in_flight.clone();
                    let seq = next_id.clone();
                    let known = created_ids.clone();
                    let violations = parent_order_violations.clone();
                    let tokens = seen_tokens.clone();
                    move |headers: HeaderMap, Json(body): Json<serde_json::Value>| {
                        let cur = cur.clone();
                        let mx = mx.clone();
                        let seq = seq.clone();
                        let known = known.clone();
                        let violations = violations.clone();
                        let tokens = tokens.clone();
                        async move {
                            let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                            mx.fetch_max(now, Ordering::SeqCst);
                            if let Some(auth) = headers
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                            {
                                tokens.lock().insert(auth.to_string());
                            }
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            if !known.lock().contains(&parent) {
                                violations.fetch_add(1, Ordering::SeqCst);
                            }
                            tokio::time::sleep(Duration::from_millis(45)).await;
                            let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                            known.lock().insert(id.clone());
                            cur.fetch_sub(1, Ordering::SeqCst);
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "size": "0"
                                })),
                            )
                        }
                    }
                }),
            )
            .route(
                "/files/:id/copy",
                post({
                    let cur = in_flight.clone();
                    let mx = max_in_flight.clone();
                    let seq = next_id.clone();
                    let known = created_ids.clone();
                    let violations = parent_order_violations.clone();
                    let tokens = seen_tokens.clone();
                    move |AxumPath(_src_id): AxumPath<String>,
                          headers: HeaderMap,
                          Json(body): Json<serde_json::Value>| {
                        let cur = cur.clone();
                        let mx = mx.clone();
                        let seq = seq.clone();
                        let known = known.clone();
                        let violations = violations.clone();
                        let tokens = tokens.clone();
                        async move {
                            let now = cur.fetch_add(1, Ordering::SeqCst) + 1;
                            mx.fetch_max(now, Ordering::SeqCst);
                            if let Some(auth) = headers
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                            {
                                tokens.lock().insert(auth.to_string());
                            }
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            if !known.lock().contains(&parent) {
                                violations.fetch_add(1, Ordering::SeqCst);
                            }
                            tokio::time::sleep(Duration::from_millis(45)).await;
                            let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                            cur.fetch_sub(1, Ordering::SeqCst);
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "video/x-matroska",
                                    "size": "1024"
                                })),
                            )
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
        gdrive.set_test_drive_api_base(format!("http://{}", addr));
        gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
        gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
        let dispatcher = crate::integrations::IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let expected_stream_cap = crate::gdrive::auto_cloud_write_streams(2, 0);
        let t0 = Instant::now();
        let (copied, new_root) =
            copy_cloud_folder_recursive(&coord, &dst_drive, &acc_primary, &src_root, "dst_parent")
                .await
                .unwrap();
        let elapsed = t0.elapsed();
        srv_handle.abort();

        assert_eq!(copied, 33, "expected 1 root + 8 L1 + 8 L2 + 16 files = 33");
        assert_eq!(new_root.name, "MediaPack");
        assert_eq!(
            parent_order_violations.load(Ordering::SeqCst),
            0,
            "every folder and file must reference an already-created parent"
        );
        let peak = max_in_flight.load(Ordering::SeqCst);
        assert!(
            peak > 1,
            "expected parallel folder/file writes, peak={}",
            peak
        );
        assert!(
            peak <= expected_stream_cap,
            "peak in-flight {} exceeded auto_cloud_write_streams(2, 0) = {}",
            peak,
            expected_stream_cap
        );
        assert!(
            elapsed < Duration::from_millis(1000),
            "pooled parallel copy should finish much faster than serial (~1.48s), took {:?}",
            elapsed
        );
        {
            let tokens = seen_tokens.lock();
            assert!(
                tokens.contains("Bearer tok_w1") && tokens.contains("Bearer tok_w2"),
                "writes must be distributed across both write-pool accounts, saw: {:?}",
                *tokens
            );
        }

        let persisted = coord
            .db
            .list_subtree_files_with_rel_path(&dst_drive.drive_id, &new_root.id)
            .await
            .unwrap();
        assert_eq!(
            persisted.len(),
            32,
            "expected 32 descendant nodes persisted in SQLite"
        );
    }

    #[tokio::test]
    async fn test_copy_cloud_folder_recursive_respects_read_only_primary_account() {
        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("fm_ro_copy.db")).unwrap();

        let acc_ro = GoogleAccount {
            id: "acc_ro".into(),
            name: "ReadOnlyPrimary".into(),
            email: "ro@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(10.0),
            enabled: true,
            read_only_lock: true,
            created_at: chrono::Utc::now(),
        };
        db.upsert_account(&acc_ro).await.unwrap();

        let dst_drive = DriveRecord {
            drive_id: "drv_ro".into(),
            drive_name: "RODrive".into(),
            account_id: acc_ro.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        };
        db.upsert_drive(&dst_drive).await.unwrap();

        let src_root = CloudNode {
            id: "src_root_ro".into(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: "Protected".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };

        let coord = SyncCoordinator::new(
            db,
            crate::gdrive::GoogleDriveHub::new("", 10.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );
        let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_ro, &src_root, "dst_parent")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("无可用可写账号"),
            "expected read-only protection error, got: {}",
            err
        );
    }

    #[tokio::test]
    async fn test_copy_cloud_folder_recursive_cross_drive_filters_source_read_roles() {
        use axum::{
            extract::Path as AxumPath,
            http::{HeaderMap, StatusCode},
            routing::post,
            Json, Router,
        };
        use parking_lot::Mutex;
        use std::collections::HashSet;
        use std::sync::atomic::{AtomicUsize, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("fm_xdrive_roles.db")).unwrap();

        let make_acc = |id: &str| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: false,
            created_at: chrono::Utc::now(),
        };

        let acc_no_src = make_acc("acc_no_src");
        let acc_has_src = make_acc("acc_has_src");
        db.upsert_account(&acc_no_src).await.unwrap();
        db.upsert_account(&acc_has_src).await.unwrap();

        let pool = AccountPool {
            id: "pool_xdrive".into(),
            name: "XDrivePool".into(),
            description: String::new(),
            account_ids: vec![acc_no_src.id.clone(), acc_has_src.id.clone()],
            strategy: PoolScheduleStrategy::RoundRobin,
            max_concurrency: 4,
            cooldown_base_secs: 5,
            created_at: chrono::Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let dst_drive = DriveRecord {
            drive_id: "drv_dst".into(),
            drive_name: "DstDrive".into(),
            account_id: acc_no_src.id.clone(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        };
        db.upsert_drive(&dst_drive).await.unwrap();

        // acc_no_src cannot read drv_src; acc_has_src can read drv_src.
        db.upsert_account_drive_role(&crate::models::AccountDriveRole {
            account_id: acc_no_src.id.clone(),
            drive_id: "drv_src".into(),
            role: "no_access".into(),
            can_read: false,
            can_upload: false,
            can_trash_move: false,
            error: String::new(),
            checked_at: chrono::Utc::now(),
        })
        .await
        .unwrap();
        db.upsert_account_drive_role(&crate::models::AccountDriveRole {
            account_id: acc_has_src.id.clone(),
            drive_id: "drv_src".into(),
            role: "reader".into(),
            can_read: true,
            can_upload: false,
            can_trash_move: false,
            error: String::new(),
            checked_at: chrono::Utc::now(),
        })
        .await
        .unwrap();

        let src_root = CloudNode {
            id: "src_root".into(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: "CrossDriveFolder".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
        db.upsert_node(&src_root).await.unwrap();
        for i in 0..4usize {
            db.upsert_node(&CloudNode {
                id: format!("src_f_{}", i),
                drive_id: "drv_src".into(),
                parent_id: src_root.id.clone(),
                name: format!("movie_{}.mkv", i),
                is_dir: false,
                size: 512,
                mime_type: "video/x-matroska".into(),
                md5_checksum: String::new(),
                modified_time: 0,
                trashed: false,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
            })
            .await
            .unwrap();
        }

        let copy_tokens = Arc::new(Mutex::new(HashSet::<String>::new()));
        let folder_calls = Arc::new(AtomicUsize::new(0));
        let seq = Arc::new(AtomicUsize::new(1));

        let app = Router::new()
            .route(
                "/files",
                post({
                    let fc = folder_calls.clone();
                    let seq = seq.clone();
                    move |Json(body): Json<serde_json::Value>| {
                        let fc = fc.clone();
                        let seq = seq.clone();
                        async move {
                            fc.fetch_add(1, Ordering::SeqCst);
                            let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "size": "0"
                                })),
                            )
                        }
                    }
                }),
            )
            .route(
                "/files/:id/copy",
                post({
                    let tokens = copy_tokens.clone();
                    let seq = seq.clone();
                    move |AxumPath(_src_id): AxumPath<String>,
                          headers: HeaderMap,
                          Json(body): Json<serde_json::Value>| {
                        let tokens = tokens.clone();
                        let seq = seq.clone();
                        async move {
                            let auth = headers
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("")
                                .to_string();
                            tokens.lock().insert(auth.clone());
                            if auth == "Bearer tok_no_src" {
                                return (
                                    StatusCode::NOT_FOUND,
                                    Json(serde_json::json!({"error": {"code": 404, "message": "File not found"}})),
                                );
                            }
                            let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "video/x-matroska",
                                    "size": "512"
                                })),
                            )
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
        gdrive.set_test_drive_api_base(format!("http://{}", addr));
        gdrive.seed_test_access_token(&acc_no_src.id, "tok_no_src");
        gdrive.seed_test_access_token(&acc_has_src.id, "tok_has_src");
        let coord = SyncCoordinator::new(
            db,
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let (copied, _) =
            copy_cloud_folder_recursive(&coord, &dst_drive, &acc_no_src, &src_root, "dst_parent")
                .await
                .unwrap();
        assert_eq!(copied, 5, "expected 1 root folder + 4 files copied");
        {
            let tokens = copy_tokens.lock();
            assert!(
                !tokens.contains("Bearer tok_no_src"),
                "account with cached can_read=false on src_drive must not be used for copy_file, saw: {:?}",
                *tokens
            );
            assert!(tokens.contains("Bearer tok_has_src"));
        }

        // Now mark acc_has_src as no_access on drv_src too: copy must bail before creating root folder.
        coord
            .db
            .upsert_account_drive_role(&crate::models::AccountDriveRole {
                account_id: acc_has_src.id.clone(),
                drive_id: "drv_src".into(),
                role: "no_access".into(),
                can_read: false,
                can_upload: false,
                can_trash_move: false,
                error: String::new(),
                checked_at: chrono::Utc::now(),
            })
            .await
            .unwrap();
        let before_folders = folder_calls.load(Ordering::SeqCst);
        let err =
            copy_cloud_folder_recursive(&coord, &dst_drive, &acc_no_src, &src_root, "dst_parent")
                .await
                .unwrap_err();
        srv_handle.abort();
        assert!(
            err.to_string().contains("读取权限"),
            "expected missing source read permission error, got: {}",
            err
        );
        assert_eq!(
            folder_calls.load(Ordering::SeqCst),
            before_folders,
            "must fail fast before creating orphaned destination folder when no account can read src_drive"
        );
    }

    #[tokio::test]
    async fn test_copy_cloud_folder_recursive_403_404_does_not_poison_dst_drive_pool() {
        use axum::{
            extract::Path as AxumPath,
            http::{HeaderMap, StatusCode},
            routing::post,
            Json, Router,
        };
        use std::sync::atomic::{AtomicUsize, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("fm_no_poison.db")).unwrap();

        let make_acc = |id: &str| GoogleAccount {
            id: id.into(),
            name: id.into(),
            email: format!("{}@example.com", id),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: Some(200.0),
            enabled: true,
            read_only_lock: false,
            created_at: chrono::Utc::now(),
        };

        let acc_w1 = make_acc("acc_w1");
        let acc_w2 = make_acc("acc_w2");
        db.upsert_account(&acc_w1).await.unwrap();
        db.upsert_account(&acc_w2).await.unwrap();

        let pool = AccountPool {
            id: "pool_no_poison".into(),
            name: "NoPoisonPool".into(),
            description: String::new(),
            account_ids: vec![acc_w1.id.clone(), acc_w2.id.clone()],
            strategy: PoolScheduleStrategy::Failover,
            max_concurrency: 4,
            cooldown_base_secs: 5,
            created_at: chrono::Utc::now(),
        };
        db.upsert_pool(&pool).await.unwrap();

        let dst_drive = DriveRecord {
            drive_id: "drv_dst".into(),
            drive_name: "DstDrive".into(),
            account_id: acc_w1.id.clone(),
            watch_account_id: String::new(),
            pool_id: pool.id.clone(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            last_full_sync_at: None,
            last_inc_sync_at: None,
            total_nodes: 0,
        };
        db.upsert_drive(&dst_drive).await.unwrap();

        let src_root = CloudNode {
            id: "src_root".into(),
            drive_id: "drv_src".into(),
            parent_id: "drv_src".into(),
            name: "PartialCopy".into(),
            is_dir: true,
            size: 0,
            mime_type: "application/vnd.google-apps.folder".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        };
        db.upsert_node(&src_root).await.unwrap();
        // One file fails with 403 on acc_w1 (unreadable cross-drive source) and succeeds on acc_w2;
        // another file returns 404 for all accounts (stale externally deleted source file).
        db.upsert_node(&CloudNode {
            id: "src_f_ok".into(),
            drive_id: "drv_src".into(),
            parent_id: src_root.id.clone(),
            name: "ok.mkv".into(),
            is_dir: false,
            size: 256,
            mime_type: "video/x-matroska".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();
        db.upsert_node(&CloudNode {
            id: "src_f_stale_404".into(),
            drive_id: "drv_src".into(),
            parent_id: src_root.id.clone(),
            name: "deleted.mkv".into(),
            is_dir: false,
            size: 256,
            mime_type: "video/x-matroska".into(),
            md5_checksum: String::new(),
            modified_time: 0,
            trashed: false,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
        })
        .await
        .unwrap();

        let seq = Arc::new(AtomicUsize::new(1));
        let app = Router::new()
            .route(
                "/files",
                post({
                    let seq = seq.clone();
                    move |Json(body): Json<serde_json::Value>| {
                        let seq = seq.clone();
                        async move {
                            let id = format!("dst_dir_{}", seq.fetch_add(1, Ordering::SeqCst));
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "application/vnd.google-apps.folder",
                                    "size": "0"
                                })),
                            )
                        }
                    }
                }),
            )
            .route(
                "/files/:id/copy",
                post({
                    let seq = seq.clone();
                    move |AxumPath(src_id): AxumPath<String>,
                          headers: HeaderMap,
                          Json(body): Json<serde_json::Value>| {
                        let seq = seq.clone();
                        async move {
                            let auth = headers
                                .get(axum::http::header::AUTHORIZATION)
                                .and_then(|v| v.to_str().ok())
                                .unwrap_or("");
                            if src_id == "src_f_stale_404" {
                                return (
                                    StatusCode::NOT_FOUND,
                                    Json(serde_json::json!({
                                        "error": {"code": 404, "message": "File not found: src_f_stale_404"}
                                    })),
                                );
                            }
                            if auth == "Bearer tok_w1" {
                                return (
                                    StatusCode::FORBIDDEN,
                                    Json(serde_json::json!({
                                        "error": {"code": 403, "message": "insufficientFilePermissions"}
                                    })),
                                );
                            }
                            let id = format!("dst_file_{}", seq.fetch_add(1, Ordering::SeqCst));
                            let parent = body["parents"][0].as_str().unwrap_or("").to_string();
                            (
                                StatusCode::OK,
                                Json(serde_json::json!({
                                    "id": id,
                                    "name": body["name"],
                                    "parents": [parent],
                                    "mimeType": "video/x-matroska",
                                    "size": "256"
                                })),
                            )
                        }
                    }
                }),
            );

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let srv_handle = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let gdrive = crate::gdrive::GoogleDriveHub::new("", 200.0).unwrap();
        gdrive.set_test_drive_api_base(format!("http://{}", addr));
        gdrive.seed_test_access_token(&acc_w1.id, "tok_w1");
        gdrive.seed_test_access_token(&acc_w2.id, "tok_w2");
        let coord = SyncCoordinator::new(
            db,
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let err = copy_cloud_folder_recursive(&coord, &dst_drive, &acc_w1, &src_root, "dst_parent")
            .await
            .unwrap_err();
        assert!(
            err.to_string().contains("404"),
            "expected 404 error from stale source file, got: {}",
            err
        );

        // Both healthy dst_drive accounts must NOT have drv_dst in denied_drives.
        let snaps = coord
            .gdrive
            .get_account_health_snapshots(&[acc_w1.clone(), acc_w2.clone()]);
        for snap in &snaps {
            assert!(
                !snap.denied_drives.contains(&dst_drive.drive_id),
                "account {} must NOT be poisoned in denied_drives for {} after copy_file 403/404: {:?}",
                snap.account_id,
                dst_drive.drive_id,
                snap.denied_drives
            );
        }

        // Confirm subsequent write operations on dst_drive still succeed with acc_w1 and acc_w2.
        let follow_up = coord
            .gdrive
            .create_folder_pooled(
                std::slice::from_ref(&acc_w1),
                "write:pool_no_poison",
                PoolScheduleStrategy::Failover,
                5,
                &dst_drive.drive_id,
                "dst_parent",
                "StillWritable",
            )
            .await;
        srv_handle.abort();
        assert!(
            follow_up.is_ok(),
            "acc_w1 must remain usable for dst_drive writes after copy_file 403/404: {:?}",
            follow_up
        );

        // Confirm the succeeded file copy (ok.mkv) was drained and persisted to SQLite despite the 404 on deleted.mkv.
        let dst_nodes = coord
            .db
            .list_subtree_files_with_rel_path(&dst_drive.drive_id, "dst_dir_1")
            .await
            .unwrap();
        assert!(
            dst_nodes.iter().any(|(n, _)| n.name == "ok.mkv"),
            "already-succeeded copy ok.mkv should be persisted in SQLite before returning error"
        );
    }

    #[test]
    fn test_validate_mount_sign_file_policy_and_trailing_slash_symlinks() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let allowed_dir = tmp.path().join("allowed");
        let rclone_dir = tmp.path().join("rclone");
        let outside_dir = tmp.path().join("outside");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&allowed_dir).unwrap();
        std::fs::create_dir_all(&rclone_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();

        let data_db = data_dir.join("strmflow.db");
        let outside_secret = outside_dir.join("secret.txt");
        let outside_missing = outside_dir.join("missing.txt");
        let allowed_ok = allowed_dir.join(".mount_ok");
        let rclone_ok = rclone_dir.join(".mount_ok");
        let rclone_missing = rclone_dir.join(".mount_missing");
        std::fs::write(&data_db, b"db").unwrap();
        std::fs::write(&outside_secret, b"secret").unwrap();
        std::fs::write(&allowed_ok, b"ok").unwrap();
        std::fs::write(&rclone_ok, b"ok").unwrap();

        // 1. Operator-restricted policy (STRMFLOW_ALLOWED_LOCAL_ROOTS = allowed_dir, rclone_dir)
        let restricted = MountSignFilePolicy {
            data_dir: Some(data_dir.clone()),
            allowed_local_roots: vec![allowed_dir.clone(), rclone_dir.clone()],
        };
        assert!(
            validate_mount_sign_file_with_policy(&restricted, &rclone_ok.to_string_lossy()).is_ok()
        );
        assert!(validate_mount_sign_file_with_policy(
            &restricted,
            &rclone_missing.to_string_lossy()
        )
        .is_ok());
        for bad in [
            outside_secret.to_string_lossy().to_string(),
            outside_missing.to_string_lossy().to_string(),
            data_db.to_string_lossy().to_string(),
            format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
        ] {
            let err = validate_mount_sign_file_with_policy(&restricted, &bad).unwrap_err();
            assert!(
                is_access_denied_error(&err.to_string()),
                "expected access denied for '{}', got: {}",
                bad,
                err
            );
        }

        // 2. Unrestricted self-hosted policy (STRMFLOW_ALLOWED_LOCAL_ROOTS unset)
        let unrestricted = MountSignFilePolicy {
            data_dir: Some(data_dir.clone()),
            allowed_local_roots: Vec::new(),
        };
        assert!(validate_mount_sign_file_with_policy(
            &unrestricted,
            &outside_secret.to_string_lossy()
        )
        .is_ok());
        assert!(validate_mount_sign_file_with_policy(
            &unrestricted,
            &outside_missing.to_string_lossy()
        )
        .is_ok());
        // Missing sign_file directly under filesystem root or a non-existent top-level dir
        // (e.g. unmounted Docker `/Media/.mount_ok` or Windows `X:\.mount_ok` whose nearest
        // existing ancestor is `/` or `X:\`) must be allowed in unrestricted mode so downstream
        // mount probes report dropped-mount (HTTP 400) instead of HTTP 403, while restricted mode,
        // the root itself, and protected subtrees remain denied.
        let fs_root = tmp.path().ancestors().last().unwrap();
        let unmounted_top_level = fs_root
            .join("strmflow_nonexistent_mount_dir_test")
            .join(".mount_ok");
        let root_direct_missing = fs_root.join(".strmflow_nonexistent_mount_ok");
        for allowed_missing in [&unmounted_top_level, &root_direct_missing] {
            let s = allowed_missing.to_string_lossy();
            assert!(
                validate_mount_sign_file_with_policy(&unrestricted, &s).is_ok(),
                "unrestricted mode should allow missing sign_file under root: {}",
                s
            );
            let err = validate_mount_sign_file_with_policy(&restricted, &s).unwrap_err();
            assert!(
                is_access_denied_error(&err.to_string()),
                "restricted mode must deny '{}', got: {}",
                s,
                err
            );
        }
        let err_root =
            validate_mount_sign_file_with_policy(&unrestricted, &fs_root.to_string_lossy())
                .unwrap_err();
        assert!(
            is_access_denied_error(&err_root.to_string()),
            "root path '{}' itself must remain denied, got: {}",
            fs_root.display(),
            err_root
        );

        // Still blocks --data-dir and `..` traversal
        for bad in [
            data_db.to_string_lossy().to_string(),
            data_dir.join("missing.db").to_string_lossy().to_string(),
            format!("{}/../outside/secret.txt", allowed_dir.to_string_lossy()),
        ] {
            let err = validate_mount_sign_file_with_policy(&unrestricted, &bad).unwrap_err();
            assert!(
                is_access_denied_error(&err.to_string()),
                "expected access denied in unrestricted mode for '{}', got: {}",
                bad,
                err
            );
        }

        // 3. Unix trailing-slash symlink confinement bypass regressions
        #[cfg(unix)]
        {
            let escape_link = allowed_dir.join("escape_link");
            let escape_data = allowed_dir.join("escape_data");
            let dangling = allowed_dir.join("dangling");
            std::os::unix::fs::symlink(&outside_secret, &escape_link).unwrap();
            std::os::unix::fs::symlink(&data_db, &escape_data).unwrap();
            std::os::unix::fs::symlink(&outside_missing, &dangling).unwrap();

            let canon_allowed = canonicalize_clean(&allowed_dir).unwrap();
            let allowed_roots = vec![canon_allowed];

            let trailing_cases = [
                format!("{}/", escape_link.to_string_lossy()),
                format!("{}///", escape_link.to_string_lossy()),
                format!("{}/.", escape_link.to_string_lossy()),
                format!("{}/sub", escape_link.to_string_lossy()),
                format!("{}/", escape_data.to_string_lossy()),
                format!("{}/", dangling.to_string_lossy()),
            ];

            for case in &trailing_cases {
                let err_target = resolve_allowed_target_path_with_roots_for_data_dir(
                    Some(&data_dir),
                    case,
                    &allowed_roots,
                )
                .unwrap_err();
                assert!(
                    is_access_denied_error(&err_target.to_string()),
                    "resolve_allowed_target_path must deny '{}', got: {}",
                    case,
                    err_target
                );

                let err_sign = validate_mount_sign_file_with_policy(&restricted, case).unwrap_err();
                assert!(
                    is_access_denied_error(&err_sign.to_string()),
                    "validate_mount_sign_file (restricted) must deny '{}', got: {}",
                    case,
                    err_sign
                );
            }

            // Unrestricted mode must still deny trailing-slash symlinks to --data-dir, /etc/passwd, /etc/<missing>, and dangling symlinks
            for case in [
                "/etc/passwd".to_string(),
                "/etc/strmflow_nonexistent_mount_ok".to_string(),
                format!("{}/", escape_data.to_string_lossy()),
                format!("{}/", dangling.to_string_lossy()),
            ] {
                let err = validate_mount_sign_file_with_policy(&unrestricted, &case).unwrap_err();
                assert!(
                    is_access_denied_error(&err.to_string()),
                    "validate_mount_sign_file (unrestricted) must deny '{}', got: {}",
                    case,
                    err
                );
            }
        }
    }
}
