use crate::path_confinement::{safe_join_under_root, ScopedRootValidator};
use crate::path_utils::to_windows_io_path;
use anyhow::{anyhow, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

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

const MAX_EXISTING_STRM_COMPARE_BYTES: u64 = 64 * 1024;

/// Idempotent atomic write: skips touching disk if `.strm` already has the exact same link.
pub fn write_strm_if_changed(
    strm_path: &Path,
    content: &str,
    force_overwrite: bool,
    dry_run: bool,
) -> Result<StrmWriteOutcome> {
    let io_strm = to_windows_io_path(strm_path);
    let existing_meta = match std::fs::symlink_metadata(io_strm.as_ref()) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                anyhow::bail!("拒绝写入符号链接目标 '{}'", strm_path.display());
            }
            if !meta.file_type().is_file() {
                anyhow::bail!("拒绝写入非常规文件目标 '{}'", strm_path.display());
            }
            Some(meta)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    let existed = existing_meta.is_some();
    if let Some(meta) = existing_meta {
        if !force_overwrite
            && meta.file_type().is_file()
            && meta.len() <= MAX_EXISTING_STRM_COMPARE_BYTES
        {
            if let Ok(existing) = std::fs::read_to_string(io_strm.as_ref()) {
                if existing.trim() == content.trim() {
                    return Ok(StrmWriteOutcome::Unchanged);
                }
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
