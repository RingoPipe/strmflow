use crate::models::{CloudLinkType, StrmMode, SyncTask};
pub use crate::path_confinement::{safe_join_under_root, ScopedRootValidator};
use crate::path_utils::to_windows_io_path;
use anyhow::{anyhow, Result};
use percent_encoding::{percent_decode_str, utf8_percent_encode, AsciiSet, CONTROLS};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Characters to percent-encode inside each URL path segment (`#`, `?`, `%`, space, etc.)
const PATH_SEGMENT_ENCODE_SET: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'"')
    .add(b'#')
    .add(b'%')
    .add(b'<')
    .add(b'>')
    .add(b'?')
    .add(b'`')
    .add(b'{')
    .add(b'}')
    .add(b'[')
    .add(b']');

/// Full encode set for CloudDrive2 `/static/.../False/%2F...` where even `/` is `%2F`
const CD2_FULL_ENCODE_SET: &AsciiSet = &PATH_SEGMENT_ENCODE_SET
    .add(b'/')
    .add(b':')
    .add(b'@')
    .add(b'&')
    .add(b'=')
    .add(b'+')
    .add(b'$')
    .add(b',')
    .add(b';');

pub fn parse_ext_set(raw: &str) -> HashSet<String> {
    raw.replace('；', ";")
        .split([';', ',', ' '])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .map(|s| {
            if s.starts_with('.') {
                s
            } else {
                format!(".{}", s)
            }
        })
        .collect()
}

pub fn parse_keywords(raw: &str) -> Vec<String> {
    raw.replace('；', ";")
        .split(';')
        .map(|s| s.trim().to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

pub fn file_ext_lower(name: &str) -> String {
    Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{}", e.to_lowercase()))
        .unwrap_or_default()
}

/// Checks if a relative path belongs to a Blu-ray BDMV/VIDEO_TS raw disc fragment folder
pub fn is_bdmv_or_dvd_fragment(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/").to_uppercase();
    norm.contains("/BDMV/STREAM/")
        || norm.contains("/BDMV/CLIPINF/")
        || norm.contains("/BDMV/PLAYLIST/")
        || norm.contains("/BDMV/BACKUP/")
        || norm.starts_with("BDMV/STREAM/")
        || norm.contains("/VIDEO_TS/")
}

pub fn is_excluded_by_keywords(rel_path: &str, keywords: &[String]) -> bool {
    if keywords.is_empty() {
        return false;
    }
    let lower = rel_path.to_lowercase();
    keywords.iter().any(|kw| lower.contains(kw))
}

/// Encodes each `/`-separated path segment safely without encoding `/` itself
pub fn encode_url_path_preserving_slashes(path: &str) -> String {
    let normalized = path.replace('\\', "/");
    let leading = normalized.starts_with('/');
    let encoded_parts: Vec<String> = normalized
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|seg| utf8_percent_encode(seg, PATH_SEGMENT_ENCODE_SET).to_string())
        .collect();
    if leading {
        format!("/{}", encoded_parts.join("/"))
    } else {
        encoded_parts.join("/")
    }
}

/// Percent-encoding strategy used by a Cloud STRM protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CloudUrlEncodeMode {
    /// Full percent-encoding including `/` as `%2F` (CloudDrive2).
    Cd2Full,
    /// Per-segment percent-encoding preserving `/` separators.
    PathSegments,
}

/// Shared formatter and parser for Cloud `.strm` URLs across all [`CloudLinkType`] modes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudUrlCodec {
    pub base_url: String,
    pub intermediate_prefix: String,
    pub encode_mode: CloudUrlEncodeMode,
}

impl CloudUrlCodec {
    pub fn new(link_type: CloudLinkType, base_url: &str, url_suffix: &str) -> Self {
        let base = base_url.trim().trim_end_matches('/').to_string();
        let mut suffix = url_suffix.trim().replace('\\', "/");

        let (intermediate_prefix, encode_mode) = match link_type {
            CloudLinkType::Cd2 => {
                if suffix.is_empty() {
                    let scheme_host = base.replacen("://", "/", 1);
                    suffix = format!("/static/{}/False/", scheme_host);
                }
                if !suffix.starts_with('/') {
                    suffix = format!("/{}", suffix);
                }
                if !suffix.ends_with('/') {
                    suffix.push('/');
                }
                (suffix, CloudUrlEncodeMode::Cd2Full)
            }
            CloudLinkType::Alist => {
                if suffix.is_empty() || suffix == "/d/" {
                    suffix = "/d".to_string();
                } else {
                    suffix = suffix.trim_end_matches('/').to_string();
                    if !suffix.is_empty() && !suffix.starts_with('/') {
                        suffix = format!("/{}", suffix);
                    }
                }
                (suffix, CloudUrlEncodeMode::PathSegments)
            }
            CloudLinkType::FastembyRedia | CloudLinkType::Custom => {
                let clean_suffix = suffix.trim_end_matches('/');
                let norm_suffix = if clean_suffix.is_empty() {
                    String::new()
                } else if clean_suffix.starts_with('/') {
                    clean_suffix.to_string()
                } else {
                    format!("/{}", clean_suffix)
                };
                (norm_suffix, CloudUrlEncodeMode::PathSegments)
            }
        };

        Self {
            base_url: base,
            intermediate_prefix,
            encode_mode,
        }
    }

    pub fn from_task(task: &SyncTask) -> Self {
        Self::new(
            task.cloud_link_type,
            &task.cloud_base_url,
            &task.cloud_url_suffix,
        )
    }

    /// Formats a normalized cloud target path (with or without leading `/`) into a Cloud `.strm` URL.
    pub fn format_url(&self, target_path: &str) -> String {
        let mut target = target_path.replace('\\', "/");
        if !target.starts_with('/') {
            target = format!("/{}", target);
        }
        let encoded = match self.encode_mode {
            CloudUrlEncodeMode::Cd2Full => {
                utf8_percent_encode(&target, CD2_FULL_ENCODE_SET).to_string()
            }
            CloudUrlEncodeMode::PathSegments => encode_url_path_preserving_slashes(&target),
        };
        format!("{}{}{}", self.base_url, self.intermediate_prefix, encoded)
    }

    /// Parses a pasted Cloud `.strm` URL back into its decoded, leading-`/` cloud path.
    /// Strips query (`?`) and fragment (`#`) tails before matching `intermediate_prefix`.
    pub fn parse_cloud_path(&self, raw_url: &str) -> Option<String> {
        if self.base_url.is_empty() {
            return None;
        }
        let after_base = raw_url.strip_prefix(self.base_url.as_str())?;
        if !after_base.is_empty()
            && !after_base.starts_with('/')
            && !after_base.starts_with('?')
            && !after_base.starts_with('#')
        {
            return None;
        }
        let path_only = match after_base.split_once(['?', '#']) {
            Some((p, _)) => p,
            None => after_base,
        };
        let encoded_rel = if self.intermediate_prefix.is_empty() {
            path_only
        } else if self.intermediate_prefix.ends_with('/') {
            if path_only == self.intermediate_prefix.trim_end_matches('/') {
                ""
            } else {
                path_only.strip_prefix(self.intermediate_prefix.as_str())?
            }
        } else {
            let rest = path_only.strip_prefix(self.intermediate_prefix.as_str())?;
            if !rest.is_empty() && !rest.starts_with('/') {
                return None;
            }
            rest
        };

        let decoded = percent_decode_str(encoded_rel).decode_utf8_lossy();
        let trimmed = decoded.replace('\\', "/");
        let trimmed = trimmed.trim_matches('/');
        if trimmed.is_empty() {
            Some("/".to_string())
        } else {
            Some(format!("/{}", trimmed))
        }
    }
}

/// Builds the exact `.strm` inner content for `local` or `cloud` (`cd2` / `alist` / `fastemby_redia` / `custom`)
pub fn build_strm_content(
    task: &SyncTask,
    full_cloud_or_source_path: &str,
    rel_path: &str,
) -> String {
    build_strm_content_with_windows_local(task, full_cloud_or_source_path, rel_path, cfg!(windows))
}

pub(crate) fn build_strm_content_with_windows_local(
    task: &SyncTask,
    full_cloud_or_source_path: &str,
    rel_path: &str,
    sanitize_windows_local: bool,
) -> String {
    match task.strm_mode {
        StrmMode::Local => {
            let root = task.local_mount_root.trim_end_matches(['/', '\\']);
            let trimmed_rel = rel_path.trim_start_matches(['/', '\\']);
            let rel: Cow<'_, str> = if sanitize_windows_local {
                Cow::Owned(crate::path_utils::sanitize_windows_local_rel_path(
                    trimmed_rel,
                ))
            } else {
                Cow::Borrowed(trimmed_rel)
            };
            if root.contains('\\') {
                format!("{}\\{}", root, rel.replace('/', "\\"))
            } else {
                format!("{}/{}", root, rel.replace('\\', "/"))
            }
        }
        StrmMode::Cloud => {
            let mut target = full_cloud_or_source_path.replace('\\', "/");
            let strip = task.strm_strip_prefix.trim().replace('\\', "/");
            if !strip.is_empty() && target.starts_with(&strip) {
                target = target[strip.len()..].to_string();
            }
            if !target.starts_with('/') {
                target = format!("/{}", target);
            }
            CloudUrlCodec::from_task(task).format_url(&target)
        }
    }
}

/// Maps `rel_path` (`孤独摇滚/Season 1/S01E01.mkv`) -> `<strm_output_dir>/孤独摇滚/Season 1/S01E01.strm`
pub fn target_strm_file_path(strm_output_dir: &Path, rel_path: &str) -> Result<PathBuf> {
    ScopedRootValidator::new(strm_output_dir)?.target_strm_path(rel_path)
}

/// Async wrapper around [`safe_join_under_root`] that offloads filesystem checks onto
/// Tokio's blocking thread pool.
pub async fn safe_join_under_root_async(base: PathBuf, rel: String) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || safe_join_under_root(&base, &rel))
        .await
        .map_err(|e| anyhow!("安全路径拼接任务异常: {}", e))?
}

/// Async wrapper around [`target_strm_file_path`] that offloads filesystem checks onto
/// Tokio's blocking thread pool.
pub async fn target_strm_file_path_async(
    strm_output_dir: PathBuf,
    rel_path: String,
) -> Result<PathBuf> {
    tokio::task::spawn_blocking(move || target_strm_file_path(&strm_output_dir, &rel_path))
        .await
        .map_err(|e| anyhow!("STRM 目标路径校验任务异常: {}", e))?
}

/// Batch-validates `(strm_output_dir, rel_path)` pairs on Tokio's blocking thread pool,
/// reusing one [`ScopedRootValidator`] per distinct root directory within the batch.
pub async fn validate_target_strm_paths_batch_async(
    items: Vec<(PathBuf, String)>,
) -> Result<Vec<Result<PathBuf>>> {
    tokio::task::spawn_blocking(move || {
        let mut validators: HashMap<PathBuf, Result<ScopedRootValidator, String>> = HashMap::new();
        let mut results = Vec::with_capacity(items.len());
        for (root, rel) in items {
            let entry = validators
                .entry(root.clone())
                .or_insert_with(|| ScopedRootValidator::new(&root).map_err(|e| e.to_string()));
            match entry {
                Ok(validator) => results.push(validator.target_strm_path(&rel)),
                Err(msg) => results.push(Err(anyhow!("{}", msg))),
            }
        }
        results
    })
    .await
    .map_err(|e| anyhow!("批量 STRM 路径校验任务异常: {}", e))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StrmWriteOutcome {
    Created,
    Updated,
    Unchanged,
}

/// Idempotent atomic write: skips touching disk if `.strm` already has the exact same link.
pub fn write_strm_if_changed(
    strm_path: &Path,
    content: &str,
    force_overwrite: bool,
    dry_run: bool,
) -> Result<StrmWriteOutcome> {
    let io_strm = to_windows_io_path(strm_path);
    let existed = io_strm.exists();
    if existed && !force_overwrite {
        if let Ok(existing) = std::fs::read_to_string(io_strm.as_ref()) {
            if existing.trim() == content.trim() {
                return Ok(StrmWriteOutcome::Unchanged);
            }
        }
    }
    if !dry_run {
        crate::path_utils::atomic_write_file(strm_path, content.as_bytes())?;
    }
    Ok(if existed {
        StrmWriteOutcome::Updated
    } else {
        StrmWriteOutcome::Created
    })
}

/// Async wrapper around [`write_strm_if_changed`] that offloads synchronous disk I/O
/// onto Tokio's blocking thread pool.
pub async fn write_strm_if_changed_async(
    strm_path: PathBuf,
    content: String,
    force_overwrite: bool,
    dry_run: bool,
) -> Result<StrmWriteOutcome> {
    tokio::task::spawn_blocking(move || {
        write_strm_if_changed(&strm_path, &content, force_overwrite, dry_run)
    })
    .await
    .map_err(|e| anyhow!("STRM 异步写入任务异常: {}", e))?
}

#[cfg(test)]
#[path = "unit_tests/strm.rs"]
mod tests;
