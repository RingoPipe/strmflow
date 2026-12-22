use super::guard::{
    canonicalize_clean, lexical_normalize, strip_trailing_separators,
    strip_windows_verbatim_prefix, ACCESS_DENIED_PREFIX,
};
use crate::path_utils::{sanitize_windows_local_segment, to_windows_io_path};
use anyhow::{anyhow, bail, Result};
use std::borrow::Cow;
use std::path::{Component, Path, PathBuf};

pub(super) fn resolve_with_existing_ancestor(path: &Path) -> Result<PathBuf> {
    let clean = strip_windows_verbatim_prefix(path);
    let abs_raw = if clean.is_absolute() {
        clean
    } else {
        strip_windows_verbatim_prefix(&std::env::current_dir()?).join(clean)
    };
    let stripped_raw = strip_trailing_separators(&abs_raw);
    if std::fs::symlink_metadata(to_windows_io_path(&stripped_raw)).is_ok() {
        return canonicalize_clean(&stripped_raw).map_err(|e| {
            anyhow!(
                "{}符号链接或路径 '{}' 无法解析: {}",
                ACCESS_DENIED_PREFIX,
                path.display(),
                e
            )
        });
    }

    let abs = lexical_normalize(&stripped_raw);
    let mut suffix = Vec::new();
    let mut cur = abs.as_path();
    loop {
        let cur_stripped = strip_trailing_separators(cur);
        if std::fs::symlink_metadata(to_windows_io_path(&cur_stripped)).is_ok() {
            let mut resolved = canonicalize_clean(&cur_stripped).map_err(|e| {
                anyhow!(
                    "{}祖先路径或符号链接 '{}' 无法解析: {}",
                    ACCESS_DENIED_PREFIX,
                    cur_stripped.display(),
                    e
                )
            })?;
            for comp in suffix.into_iter().rev() {
                resolved.push(comp);
            }
            return Ok(resolved);
        }
        match (cur.parent(), cur.file_name()) {
            (Some(parent), Some(name)) if parent != cur => {
                suffix.push(name.to_os_string());
                cur = parent;
            }
            _ => return Ok(abs),
        }
    }
}

pub(super) fn sanitize_rel_for_windows(raw: &str) -> Result<String> {
    if raw.contains('\0') {
        bail!("relative path contains NUL byte");
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        bail!("relative path must not be absolute: '{}'", raw);
    }
    let normalized: Cow<'_, str> = if raw.contains('\\') {
        Cow::Owned(raw.replace('\\', "/"))
    } else {
        Cow::Borrowed(raw)
    };
    let mut out = String::with_capacity(normalized.len());
    for seg in normalized.split('/').filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." {
            bail!("relative path contains unsafe segment '{}': '{}'", seg, raw);
        }
        if !out.is_empty() {
            out.push('/');
        }
        out.push_str(&sanitize_windows_local_segment(seg));
    }
    if out.is_empty() {
        bail!("relative path is empty");
    }
    Ok(out)
}

pub(super) fn validate_and_split_rel<'a>(
    raw: &'a str,
    normalized: &'a str,
) -> Result<Vec<&'a str>> {
    if raw.contains('\0') {
        bail!("relative path contains NUL byte");
    }
    if raw.starts_with('/') || raw.starts_with('\\') {
        bail!("relative path must not be absolute: '{}'", raw);
    }
    for comp in Path::new(raw).components() {
        match comp {
            Component::Prefix(_) => bail!("relative path contains prefix component: '{}'", raw),
            Component::RootDir => bail!("relative path contains root component: '{}'", raw),
            Component::ParentDir => {
                bail!("relative path contains parent traversal '..': '{}'", raw)
            }
            Component::CurDir => bail!("relative path contains current-dir '.': '{}'", raw),
            Component::Normal(_) => {}
        }
    }

    let mut segments: Vec<&'a str> = Vec::new();
    for seg in normalized.split('/').filter(|s| !s.is_empty()) {
        if seg == "." || seg == ".." {
            bail!("relative path contains unsafe segment '{}': '{}'", seg, raw);
        }
        for comp in Path::new(seg).components() {
            match comp {
                Component::Normal(_) => {}
                _ => bail!(
                    "relative path contains invalid component '{}': '{}'",
                    seg,
                    raw
                ),
            }
        }
        segments.push(seg);
    }

    if segments.is_empty() {
        bail!("relative path is empty");
    }
    Ok(segments)
}
