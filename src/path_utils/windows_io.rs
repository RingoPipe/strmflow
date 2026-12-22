use std::borrow::Cow;
use std::path::{Path, PathBuf};

/// Returns `true` if `raw` begins with a Windows verbatim or Win32 device UNC prefix
/// (`\\?\UNC\`, `//?/UNC/`, `\\.\UNC\`, or `//./UNC/`, case-insensitively).
pub fn has_windows_unc_device_prefix(raw: &str) -> bool {
    raw.get(..8).is_some_and(|p| {
        p.eq_ignore_ascii_case(r"\\?\UNC\")
            || p.eq_ignore_ascii_case(r"\\.\UNC\")
            || p.eq_ignore_ascii_case("//?/UNC/")
            || p.eq_ignore_ascii_case("//./UNC/")
    })
}

/// Strips Windows extended-length verbatim and Win32 device prefixes
/// (`\\?\`, `\\?\UNC\`, `//?/`, `//?/UNC/`, `\\.\`, `\\.\UNC\`, `//./`, `//./UNC/`)
/// so canonicalized paths work consistently in containment checks, breadcrumbs, and JSON output.
pub fn strip_windows_verbatim_prefix_str(raw: &str) -> String {
    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\UNC\") || p.eq_ignore_ascii_case(r"\\.\UNC\"))
    {
        return format!(r"\\{}", &raw[8..]);
    }
    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case("//?/UNC/") || p.eq_ignore_ascii_case("//./UNC/"))
    {
        return format!("//{}", &raw[8..]);
    }
    if let Some(rest) = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
        .or_else(|| raw.strip_prefix(r"\\.\"))
        .or_else(|| raw.strip_prefix("//./"))
    {
        return rest.to_string();
    }
    raw.to_string()
}

/// Strips Windows extended-length verbatim and Win32 device prefixes from a `Path`.
pub fn strip_windows_verbatim_prefix(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    let stripped = strip_windows_verbatim_prefix_str(&s);
    if stripped.len() == s.len() {
        p.to_path_buf()
    } else {
        PathBuf::from(stripped)
    }
}

#[cfg(any(windows, test))]
pub(super) const WINDOWS_LONG_PATH_THRESHOLD_UTF16: usize = 240;

#[cfg(any(windows, test))]
fn is_windows_drive_absolute(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')
}

#[cfg(any(windows, test))]
fn normalize_windows_rel_segments(rest: &str) -> Vec<&str> {
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split(['\\', '/']) {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts
}

#[cfg(any(windows, test))]
fn normalize_windows_drive_path(raw: &str) -> String {
    let drive = &raw[..2];
    let parts = normalize_windows_rel_segments(&raw[3..]);
    if parts.is_empty() {
        format!(r"{}\", drive)
    } else {
        format!(r"{}\{}", drive, parts.join(r"\"))
    }
}

#[cfg(any(windows, test))]
fn normalize_windows_unc_body(raw_after_prefix: &str) -> Option<String> {
    let mut iter = raw_after_prefix
        .split(['\\', '/'])
        .filter(|s| !s.is_empty());
    let server = iter.next()?;
    let share = iter.next()?;
    let mut parts: Vec<&str> = Vec::new();
    for seg in iter {
        match seg {
            "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    if parts.is_empty() {
        Some(format!(r"{}\{}", server, share))
    } else {
        Some(format!(r"{}\{}\{}", server, share, parts.join(r"\")))
    }
}

#[cfg(any(windows, test))]
pub(super) fn format_windows_io_path_str(raw: &str) -> Cow<'_, str> {
    if raw.is_empty() || raw.starts_with(r"\\.\") || raw.starts_with("//./") {
        return Cow::Borrowed(raw);
    }

    if raw
        .get(..8)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"\\?\UNC\") || p.eq_ignore_ascii_case("//?/UNC/"))
    {
        if let Some(body) = normalize_windows_unc_body(&raw[8..]) {
            let formatted = format!(r"\\?\UNC\{}", body);
            return if formatted == raw {
                Cow::Borrowed(raw)
            } else {
                Cow::Owned(formatted)
            };
        }
        return Cow::Borrowed(raw);
    }
    if let Some(rest) = raw
        .strip_prefix(r"\\?\")
        .or_else(|| raw.strip_prefix("//?/"))
    {
        let formatted = if is_windows_drive_absolute(rest) {
            format!(r"\\?\{}", normalize_windows_drive_path(rest))
        } else {
            let parts = normalize_windows_rel_segments(rest);
            format!(r"\\?\{}", parts.join(r"\"))
        };
        return if formatted == raw {
            Cow::Borrowed(raw)
        } else {
            Cow::Owned(formatted)
        };
    }

    if is_windows_drive_absolute(raw) {
        let normalized = normalize_windows_drive_path(raw);
        if normalized.encode_utf16().count() >= WINDOWS_LONG_PATH_THRESHOLD_UTF16 {
            return Cow::Owned(format!(r"\\?\{}", normalized));
        }
        return Cow::Borrowed(raw);
    }

    if let Some(rest) = raw.strip_prefix(r"\\").or_else(|| raw.strip_prefix("//")) {
        if let Some(body) = normalize_windows_unc_body(rest) {
            if 2 + body.encode_utf16().count() >= WINDOWS_LONG_PATH_THRESHOLD_UTF16 {
                return Cow::Owned(format!(r"\\?\UNC\{}", body));
            }
        }
        return Cow::Borrowed(raw);
    }

    Cow::Borrowed(raw)
}

/// Converts an absolute Windows drive or UNC path at or above 240 UTF-16 code units
/// (or an existing verbatim path) into a normalized Win32 extended-length path (`\\?\` or
/// `\\?\UNC\`) for filesystem I/O. Zero-cost pass-through on non-Windows targets.
pub fn to_windows_io_path(path: &Path) -> Cow<'_, Path> {
    #[cfg(not(windows))]
    {
        Cow::Borrowed(path)
    }
    #[cfg(windows)]
    {
        let Some(raw) = path.to_str() else {
            return Cow::Borrowed(path);
        };
        if raw.is_empty() || raw.starts_with(r"\\.\") || raw.starts_with("//./") {
            return Cow::Borrowed(path);
        }
        let is_rooted_or_verbatim = raw.starts_with(r"\\?\")
            || raw.starts_with("//?/")
            || is_windows_drive_absolute(raw)
            || raw.starts_with(r"\\")
            || raw.starts_with("//");
        if is_rooted_or_verbatim {
            return match format_windows_io_path_str(raw) {
                Cow::Borrowed(_) => Cow::Borrowed(path),
                Cow::Owned(formatted) => Cow::Owned(PathBuf::from(formatted)),
            };
        }
        if let Ok(cwd) = std::env::current_dir() {
            let joined = strip_windows_verbatim_prefix(&cwd).join(path);
            if let Some(joined_str) = joined.to_str() {
                if let Cow::Owned(formatted) = format_windows_io_path_str(joined_str) {
                    return Cow::Owned(PathBuf::from(formatted));
                }
            }
        }
        Cow::Borrowed(path)
    }
}

/// Canonicalizes `p` and strips any Windows verbatim or device prefix from the result.
#[allow(clippy::disallowed_methods)]
pub fn canonicalize_clean(p: &Path) -> std::io::Result<PathBuf> {
    let io_path = to_windows_io_path(p);
    std::fs::canonicalize(io_path.as_ref()).map(|c| strip_windows_verbatim_prefix(&c))
}
