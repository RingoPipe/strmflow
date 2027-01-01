use super::super::guard::{
    canonicalize_clean, is_direct_symlink, is_in_data_dir_path, is_protected_system_path,
    overlaps_data_dir_path, strip_trailing_separators, ACCESS_DENIED_PREFIX,
};
use super::ancestor::resolve_nonexistent_path_from_ancestor_inner;
use super::types::LocalConfinementPolicy;
use crate::path_utils::{path_eq, path_eq_or_starts_with, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

fn validate_local_root_with_policy_inner(
    policy: &LocalConfinementPolicy,
    raw_path: &str,
    require_existing: bool,
    extra_allowed_exact: Option<&Path>,
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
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
    let operator_restricted = policy.has_operator_restrictions();
    let operator_bases = if operator_restricted {
        policy.resolve_operator_allowed_local_bases()
    } else {
        Vec::new()
    };
    let data_dir = policy.data_dir.as_deref();

    let stripped = strip_trailing_separators(path);
    if std::fs::symlink_metadata(to_windows_io_path(&stripped)).is_ok() {
        let canon = canonicalize_clean(&stripped)
            .map_err(|_| anyhow!("{}无法解析目录 '{}'", ACCESS_DENIED_PREFIX, trimmed))?;
        if !to_windows_io_path(&canon).is_dir() {
            bail!("目录 '{}' 不是文件夹", trimmed);
        }
        if is_protected_system_path(&canon) {
            bail!(
                "{}禁止将受保护的系统目录 '{}' 配置为本地根目录",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        if overlaps_data_dir_path(data_dir, path) || overlaps_data_dir_path(data_dir, &canon) {
            bail!(
                "{}禁止将应用数据目录或其祖先目录 '{}' 配置为本地根目录",
                ACCESS_DENIED_PREFIX,
                trimmed
            );
        }
        let allowed_by_extra = extra_allowed_exact.is_some_and(|extra| path_eq(&canon, extra));
        if operator_restricted
            && !allowed_by_extra
            && (operator_bases.is_empty()
                || !operator_bases
                    .iter()
                    .any(|base| path_eq_or_starts_with(&canon, base)))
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

    let (canon_ancestor, resolved) = resolve_nonexistent_path_from_ancestor_inner(trimmed, true)?;
    if is_protected_system_path(&resolved) {
        bail!(
            "{}禁止将受保护的系统目录 '{}' 配置为本地根目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    if is_in_data_dir_path(data_dir, &canon_ancestor)
        || overlaps_data_dir_path(data_dir, path)
        || overlaps_data_dir_path(data_dir, &resolved)
    {
        bail!(
            "{}禁止将应用数据目录或其祖先目录 '{}' 配置为本地根目录",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    let allowed_by_extra = extra_allowed_exact.is_some_and(|extra| path_eq(&resolved, extra));
    if operator_restricted
        && !allowed_by_extra
        && (operator_bases.is_empty()
            || !operator_bases.iter().any(|base| {
                path_eq_or_starts_with(&canon_ancestor, base)
                    && path_eq_or_starts_with(&resolved, base)
            }))
    {
        bail!(
            "{}目录 '{}' 不在允许的本地根目录白名单 (STRMFLOW_ALLOWED_LOCAL_ROOTS) 范围内",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
    Ok(resolved)
}

/// Validates a configured local root against protected system paths, `--data-dir`, and optional
/// operator `STRMFLOW_ALLOWED_LOCAL_ROOTS` allowlist rules without requiring `SyncCoordinator`.
pub fn validate_local_root_with_policy(
    policy: &LocalConfinementPolicy,
    raw_path: &str,
    require_existing: bool,
) -> Result<PathBuf> {
    validate_local_root_with_policy_inner(policy, raw_path, require_existing, None)
}

/// Validates a configured `logging.log_dir` path against protected system paths, `--data-dir`,
/// direct symlinks, and operator `STRMFLOW_ALLOWED_LOCAL_ROOTS`, while permitting an explicit
/// canonical `default_log_dir` when provided.
pub fn validate_log_dir_with_policy(
    policy: &LocalConfinementPolicy,
    raw_path: &str,
    default_log_dir: Option<&Path>,
) -> Result<PathBuf> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() || trimmed.contains('\0') || trimmed.chars().any(|c| c.is_control()) {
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
    validate_local_root_with_policy_inner(policy, trimmed, false, default_log_dir)
}
