use super::guard::{
    canonicalize_clean, has_parent_dir_component, is_direct_symlink, is_in_data_dir_lexical,
    is_in_data_dir_path, is_protected_system_path, is_protected_system_path_lexical,
    overlaps_data_dir_path, path_to_display_slash, strip_trailing_separators, ACCESS_DENIED_PREFIX,
};
use crate::path_utils::{path_eq, path_eq_or_starts_with, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Coordinator-free snapshot of local root and log directory confinement policy.
#[derive(Clone, Debug, Default)]
pub struct LocalConfinementPolicy {
    pub data_dir: Option<PathBuf>,
    pub allowed_local_roots: Vec<PathBuf>,
}

impl LocalConfinementPolicy {
    pub fn new(data_dir: Option<PathBuf>, allowed_local_roots: Vec<PathBuf>) -> Self {
        Self {
            data_dir,
            allowed_local_roots,
        }
    }

    pub fn has_operator_restrictions(&self) -> bool {
        self.allowed_local_roots
            .iter()
            .any(|p| !p.to_string_lossy().trim().is_empty())
    }

    pub fn resolve_operator_allowed_local_bases(&self) -> Vec<PathBuf> {
        resolve_operator_allowed_local_bases_for_policy(
            self.data_dir.as_deref(),
            &self.allowed_local_roots,
        )
    }
}

/// Snapshot of the mount `sign_file` confinement policy that can be safely moved
/// into `tokio::task::spawn_blocking` without holding references to `SyncCoordinator`.
#[derive(Clone, Debug, Default)]
pub struct MountSignFilePolicy {
    pub data_dir: Option<PathBuf>,
    pub raw_data_dir: Option<PathBuf>,
    pub allowed_local_roots: Vec<PathBuf>,
}

impl MountSignFilePolicy {
    pub fn new(
        data_dir: Option<PathBuf>,
        raw_data_dir: Option<PathBuf>,
        allowed_local_roots: Vec<PathBuf>,
    ) -> Self {
        Self {
            data_dir,
            raw_data_dir,
            allowed_local_roots,
        }
    }

    pub fn has_operator_restrictions(&self) -> bool {
        self.allowed_local_roots
            .iter()
            .any(|p| !p.to_string_lossy().trim().is_empty())
    }
}

pub fn resolve_operator_allowed_local_bases_for_policy(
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
        if !to_windows_io_path(&canon).is_dir() {
            continue;
        }
        if is_protected_system_path(&canon) || overlaps_data_dir_path(data_dir, &canon) {
            continue;
        }
        if !bases.iter().any(|b| path_eq(b, &canon)) {
            bases.push(canon);
        }
    }
    bases
}

pub(super) fn resolve_nonexistent_path_from_ancestor_inner(
    trimmed: &str,
    require_ancestor_dir: bool,
) -> Result<(PathBuf, PathBuf)> {
    let stripped = strip_trailing_separators(Path::new(trimmed));
    let path = stripped.as_path();
    let mut suffix: Vec<OsString> = Vec::new();
    let mut cur = path;
    loop {
        if std::fs::symlink_metadata(to_windows_io_path(cur)).is_ok() {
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

    // Reject any `..`, root, or prefix components in the non-existent suffix.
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
    if require_ancestor_dir && !to_windows_io_path(&canon_ancestor).is_dir() {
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

fn validate_local_root_with_policy_inner(
    policy: &LocalConfinementPolicy,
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
    validate_local_root_with_policy_inner(policy, trimmed, false, default_log_dir)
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
