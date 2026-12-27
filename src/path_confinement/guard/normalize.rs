use crate::path_utils::{
    canonicalize_clean, strip_windows_verbatim_prefix, strip_windows_verbatim_prefix_str,
    to_windows_io_path,
};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

pub(crate) fn lexical_normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Prefix(pref) => out.push(pref.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                } else if !p.is_absolute()
                    && !matches!(
                        out.components().next_back(),
                        Some(Component::RootDir | Component::Prefix(_))
                    )
                {
                    out.push("..");
                }
            }
            Component::Normal(seg) => out.push(seg),
        }
    }
    out
}

pub fn path_to_display_slash(p: &Path) -> String {
    strip_windows_verbatim_prefix_str(&p.to_string_lossy()).replace('\\', "/")
}

fn is_windows_drive_root_str(trimmed: &str) -> bool {
    trimmed.len() == 2
        && trimmed.as_bytes()[0].is_ascii_alphabetic()
        && trimmed.as_bytes()[1] == b':'
}

pub(super) fn resolve_best_effort_canonical(p: &Path) -> PathBuf {
    let clean_p = strip_windows_verbatim_prefix(p);
    if let Ok(canon) = canonicalize_clean(&clean_p) {
        return canon;
    }
    let norm = lexical_normalize(&clean_p);
    let mut suffix: Vec<OsString> = Vec::new();
    let mut cur = norm.as_path();
    while !cur.as_os_str().is_empty() {
        if let Ok(canon) = canonicalize_clean(cur) {
            let mut full = canon;
            for seg in suffix.into_iter().rev() {
                full.push(seg);
            }
            return full;
        }
        let Some(fname) = cur.file_name() else {
            break;
        };
        suffix.push(fname.to_os_string());
        let Some(parent) = cur.parent() else {
            break;
        };
        if parent == cur {
            break;
        }
        cur = parent;
    }
    norm
}

pub(in crate::path_confinement) fn has_parent_dir_component(trimmed: &str) -> bool {
    let normalized = trimmed.replace('\\', "/");
    Path::new(trimmed)
        .components()
        .any(|c| matches!(c, Component::ParentDir))
        || Path::new(&normalized)
            .components()
            .any(|c| matches!(c, Component::ParentDir))
}

/// Strips trailing path separators (`/` and `\`) and trailing `/.` / `\.` segments
/// while preserving filesystem roots (`/` and Windows drive roots like `C:\`, `C:/`, `\\?\C:\`).
/// This prevents POSIX `lstat()` (`std::fs::symlink_metadata`) from dereferencing a symlinked
/// directory when a trailing slash is present (e.g. `/allowed/link_in/`).
pub fn strip_trailing_separators(p: &Path) -> PathBuf {
    let Some(s) = p.to_str() else {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let bytes = p.as_os_str().as_bytes();
            if bytes.is_empty() {
                return PathBuf::new();
            }
            let mut cur = bytes;
            loop {
                while cur.len() > 1 && cur.ends_with(b"/") {
                    cur = &cur[..cur.len() - 1];
                }
                if cur.len() > 2 && cur.ends_with(b"/.") {
                    cur = &cur[..cur.len() - 2];
                    continue;
                }
                break;
            }
            return PathBuf::from(std::ffi::OsStr::from_bytes(cur));
        }
        #[cfg(not(unix))]
        {
            return p.to_path_buf();
        }
    };
    if s.is_empty() {
        return PathBuf::new();
    }
    let mut cur = s;
    loop {
        let next = cur.trim_end_matches(['/', '\\']);
        if let Some(without_dot) = next.strip_suffix("/.").or_else(|| next.strip_suffix(r"\.")) {
            if !without_dot.is_empty() {
                cur = without_dot;
                continue;
            }
        }
        cur = next;
        break;
    }
    if cur.is_empty() {
        // Path was all separators (e.g. "/" or "///" or "\").
        let first = if s.starts_with('\\') { "\\" } else { "/" };
        return PathBuf::from(first);
    }
    // Preserve Windows drive root like "C:\", "C:/", "\\?\C:\".
    if is_windows_drive_root_str(cur)
        || cur
            .strip_prefix(r"\\?\")
            .or_else(|| cur.strip_prefix("//?/"))
            .or_else(|| cur.strip_prefix(r"\\.\"))
            .or_else(|| cur.strip_prefix("//./"))
            .is_some_and(is_windows_drive_root_str)
    {
        if let Some(rest) = s.get(cur.len()..) {
            if rest.starts_with('\\') {
                return PathBuf::from(format!(r"{}\", cur));
            }
            if rest.starts_with('/') {
                return PathBuf::from(format!("{}/", cur));
            }
        }
        return PathBuf::from(cur);
    }
    PathBuf::from(cur)
}

/// Returns `true` if `p` itself is a symlink, safely stripping trailing separators
/// so POSIX `lstat()` does not follow a trailing `/` on symlinked directories.
pub fn is_direct_symlink(p: &Path) -> bool {
    let stripped = strip_trailing_separators(p);
    std::fs::symlink_metadata(to_windows_io_path(&stripped))
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
}

/// Returns the canonical path of the default `./logs` directory relative to the
/// process working directory (e.g. `/app/logs` in Docker).
pub fn default_log_dir_canonical() -> Option<PathBuf> {
    let default_raw = crate::models::LoggingConfig::default().log_dir;
    let default_rel = Path::new(default_raw.trim());
    let cwd = std::env::current_dir().ok()?;
    let canon_cwd = canonicalize_clean(&cwd).ok()?;
    let mut resolved = canon_cwd;
    for comp in default_rel.components() {
        match comp {
            Component::CurDir => {}
            Component::Normal(seg) => resolved.push(seg),
            _ => return None,
        }
    }
    Some(resolved)
}
