use super::context::is_path_within_allowed_roots_for_data_dir;
use crate::path_confinement::guard::{
    canonicalize_clean, is_in_data_dir_path, is_protected_system_path, path_to_display_slash,
    strip_trailing_separators, ACCESS_DENIED_PREFIX,
};
use crate::path_confinement::policy::resolve_nonexistent_path_from_ancestor_inner;
use crate::path_utils::{path_eq_or_starts_with, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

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
