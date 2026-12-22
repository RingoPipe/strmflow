use super::guard::{
    canonicalize_clean, is_in_data_dir_path, is_protected_canonical_path, is_protected_system_path,
    lexical_normalize, overlaps_data_dir_path, path_to_display_slash, strip_trailing_separators,
    strip_windows_verbatim_prefix, ACCESS_DENIED_PREFIX,
};
use super::policy::resolve_nonexistent_path_from_ancestor_inner;
use crate::path_utils::{path_eq, path_eq_or_starts_with, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct LocalConfinementContext {
    allowed_roots: Vec<PathBuf>,
    data_dir_candidates: Vec<PathBuf>,
}

impl LocalConfinementContext {
    pub fn new(data_dir: Option<&Path>, allowed_roots: Vec<PathBuf>) -> Self {
        let mut data_dir_candidates = Vec::new();
        if let Some(dd) = data_dir {
            let clean_dd = lexical_normalize(&strip_windows_verbatim_prefix(dd));
            if !clean_dd.as_os_str().is_empty() {
                if let Ok(canon_dd) = canonicalize_clean(&clean_dd) {
                    if !path_eq(&canon_dd, &clean_dd) {
                        data_dir_candidates.push(canon_dd);
                    }
                }
                data_dir_candidates.push(clean_dd);
            }
        }
        Self {
            allowed_roots,
            data_dir_candidates,
        }
    }

    pub fn is_canonical_path_allowed(&self, canonical_path: &Path) -> bool {
        if is_protected_canonical_path(canonical_path) {
            return false;
        }
        let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(canonical_path));
        !self
            .data_dir_candidates
            .iter()
            .any(|dd| path_eq_or_starts_with(&clean_p, dd))
            && self
                .allowed_roots
                .iter()
                .any(|root| path_eq_or_starts_with(&clean_p, root))
    }

    pub fn check_symlink_target(&self, p: &Path) -> Result<PathBuf> {
        let canon = canonicalize_clean(p).map_err(|_| {
            anyhow!(
                "{}拒绝跟随无效或越界符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            )
        })?;
        if !self.is_canonical_path_allowed(&canon) {
            bail!(
                "{}拒绝跟随指向允许根目录之外的符号链接 '{}'",
                ACCESS_DENIED_PREFIX,
                p.display()
            );
        }
        Ok(canon)
    }
}

pub fn is_path_within_allowed_roots_for_data_dir(
    data_dir: Option<&Path>,
    canonical_path: &Path,
    allowed_roots: &[PathBuf],
) -> bool {
    !is_protected_system_path(canonical_path)
        && !is_in_data_dir_path(data_dir, canonical_path)
        && allowed_roots
            .iter()
            .any(|root| path_eq_or_starts_with(canonical_path, root))
}

pub fn resolve_allowed_existing_path_with_roots_for_data_dir(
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
            if std::fs::symlink_metadata(to_windows_io_path(&stripped)).is_ok() {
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
    if !allowed_roots
        .iter()
        .any(|root| path_eq_or_starts_with(&canon, root))
    {
        bail!(
            "{}路径 '{}' 不在允许的本地根目录范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(canon)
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

#[derive(Debug, Clone)]
pub struct ResolvedLocalMutationPath {
    /// Non-dereferenced entry path (`canon_parent.join(fname)` for symlinks, `canon` otherwise).
    pub entry_path: PathBuf,
    /// Canonicalized target path for reading content or inspecting target type.
    pub target_path: PathBuf,
    /// Whether `entry_path` itself is a symlink.
    pub is_symlink: bool,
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
    if trimmed.is_empty() || trimmed.contains('\0') {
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

pub fn resolve_allowed_target_path_with_roots_for_data_dir(
    data_dir: Option<&Path>,
    raw_path: &str,
    allowed_roots: &[PathBuf],
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') {
        bail!("{}路径不能为空或包含非法字符", ACCESS_DENIED_PREFIX);
    }
    let stripped = strip_trailing_separators(Path::new(trimmed));
    if std::fs::symlink_metadata(to_windows_io_path(&stripped)).is_ok() {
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
    if !to_windows_io_path(&canon_ancestor).is_dir() {
        bail!(
            "父路径 '{}' 不是目录",
            path_to_display_slash(&canon_ancestor)
        );
    }
    Ok(resolved)
}

pub fn check_symlink_confined_for_data_dir(
    data_dir: Option<&Path>,
    p: &Path,
    allowed_roots: &[PathBuf],
) -> Result<bool> {
    let meta = std::fs::symlink_metadata(to_windows_io_path(p))?;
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
