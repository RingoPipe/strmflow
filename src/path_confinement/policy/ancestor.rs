use super::super::guard::{
    canonicalize_clean, path_to_display_slash, strip_trailing_separators, ACCESS_DENIED_PREFIX,
};
use crate::path_utils::to_windows_io_path;
use anyhow::{anyhow, bail, Result};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

pub(in crate::path_confinement) fn resolve_nonexistent_path_from_ancestor_inner(
    trimmed: &str,
    require_ancestor_dir: bool,
) -> Result<(PathBuf, PathBuf)> {
    let stripped = strip_trailing_separators(Path::new(trimmed));
    let path = stripped.as_path();
    // Reject `..` before probing ancestors because Win32 lexically collapses `missing/..` on disk.
    if path
        .components()
        .any(|comp| matches!(comp, Component::ParentDir))
    {
        bail!(
            "{}路径 '{}' 包含禁止的父目录遍历组件",
            ACCESS_DENIED_PREFIX,
            trimmed
        );
    }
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
