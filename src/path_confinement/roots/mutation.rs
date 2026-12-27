use super::resolve::resolve_allowed_existing_path_with_roots_for_data_dir;
use crate::path_confinement::guard::{
    is_protected_system_path, overlaps_data_dir_path, strip_trailing_separators,
    ACCESS_DENIED_PREFIX,
};
use crate::path_utils::{path_eq_or_starts_with, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct ResolvedLocalMutationPath {
    /// Non-dereferenced entry path (`canon_parent.join(fname)` for symlinks, `canon` otherwise).
    pub entry_path: PathBuf,
    /// Canonicalized target path for reading content or inspecting target type.
    pub target_path: PathBuf,
    /// Whether `entry_path` itself is a symlink.
    pub is_symlink: bool,
}

pub fn resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
    data_dir: Option<&Path>,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    let canon =
        resolve_allowed_existing_path_with_roots_for_data_dir(data_dir, trimmed, allowed_roots)?;
    if allowed_roots
        .iter()
        .any(|root| path_eq_or_starts_with(root, &canon))
    {
        bail!(
            "{}禁止删除、重命名或移动已配置的本地根目录或其祖先目录 '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if overlaps_data_dir_path(data_dir, Path::new(trimmed))
        || overlaps_data_dir_path(data_dir, &canon)
    {
        bail!(
            "{}禁止删除、重命名或移动应用数据目录或其祖先目录 '{}'",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(canon)
}

/// Resolves an existing local path for mutating operations (delete, rename, move, upload-move).
/// For confined symlinks, validates that the target stays inside `allowed_roots` and is not
/// dangling, then returns the non-dereferenced symlink entry path so mutations act on the link
/// itself without modifying or unlinking the underlying target.
pub fn resolve_allowed_existing_mutation_path_with_roots_for_data_dir(
    data_dir: Option<&Path>,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<ResolvedLocalMutationPath> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let stripped = strip_trailing_separators(Path::new(trimmed));
    if let Ok(meta) = std::fs::symlink_metadata(to_windows_io_path(&stripped)) {
        if meta.file_type().is_symlink() {
            let target_path = resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir,
                trimmed,
                allowed_roots,
            )?;
            let parent = stripped
                .parent()
                .ok_or_else(|| anyhow!("{}无法解析符号链接父目录", ACCESS_DENIED_PREFIX))?;
            let canon_parent = resolve_allowed_existing_path_with_roots_for_data_dir(
                data_dir,
                &parent.to_string_lossy(),
                allowed_roots,
            )?;
            let fname = stripped
                .file_name()
                .ok_or_else(|| anyhow!("{}非法符号链接名称", ACCESS_DENIED_PREFIX))?;
            let entry_path = canon_parent.join(fname);
            if allowed_roots
                .iter()
                .any(|root| path_eq_or_starts_with(root, &entry_path))
            {
                bail!(
                    "{}禁止删除、重命名或移动已配置的本地根目录或其祖先目录 '{}'",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
            if overlaps_data_dir_path(data_dir, Path::new(trimmed))
                || overlaps_data_dir_path(data_dir, &entry_path)
            {
                bail!(
                    "{}禁止删除、重命名或移动应用数据目录或其祖先目录 '{}'",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
            if is_protected_system_path(&entry_path) {
                bail!(
                    "{}禁止操作受保护的系统路径 '{}'",
                    ACCESS_DENIED_PREFIX,
                    trimmed
                );
            }
            return Ok(ResolvedLocalMutationPath {
                entry_path,
                target_path,
                is_symlink: true,
            });
        }
    }

    let canon = resolve_allowed_existing_strict_descendant_with_roots_for_data_dir(
        data_dir,
        trimmed,
        allowed_roots,
    )?;
    Ok(ResolvedLocalMutationPath {
        entry_path: canon.clone(),
        target_path: canon,
        is_symlink: false,
    })
}
