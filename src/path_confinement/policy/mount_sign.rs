use super::super::guard::{
    canonicalize_clean, has_parent_dir_component, is_in_data_dir_lexical, is_in_data_dir_path,
    is_protected_system_path, is_protected_system_path_lexical, strip_trailing_separators,
    ACCESS_DENIED_PREFIX,
};
use super::ancestor::resolve_nonexistent_path_from_ancestor_inner;
use super::types::{resolve_operator_allowed_local_bases_for_policy, MountSignFilePolicy};
use crate::path_utils::{path_eq_or_starts_with, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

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
    if is_in_data_dir_lexical(policy.data_dir.as_deref(), path)
        || is_in_data_dir_lexical(policy.raw_data_dir.as_deref(), path)
    {
        bail!(
            "{}禁止将应用数据目录路径 '{}' 用作挂载标志文件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(())
}

/// Full filesystem validation for a mount-check `sign_file`, aligned with
/// `validate_local_root_with_policy` / `validate_log_dir_with_policy`.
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
    if std::fs::symlink_metadata(to_windows_io_path(&stripped)).is_ok() {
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
                || !operator_bases
                    .iter()
                    .any(|base| path_eq_or_starts_with(&canon, base)))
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
            || !operator_bases.iter().any(|base| {
                path_eq_or_starts_with(&canon_ancestor, base)
                    && path_eq_or_starts_with(&resolved, base)
            }))
    {
        bail!(
            "{}标志文件路径 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(resolved)
}
