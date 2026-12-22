pub use crate::path_utils::{
    canonicalize_clean, strip_windows_verbatim_prefix, strip_windows_verbatim_prefix_str,
};
use crate::path_utils::{
    path_eq, path_eq_or_starts_with, path_strictly_within, to_windows_io_path,
};
use anyhow::{bail, Result};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

pub const ACCESS_DENIED_PREFIX: &str = "访问被拒绝：";

pub fn is_access_denied_error(msg: &str) -> bool {
    msg.starts_with(ACCESS_DENIED_PREFIX)
}

pub fn validate_single_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || trimmed == "."
        || trimmed == ".."
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains('\0')
    {
        bail!("文件名 '{}' 不合法（不能包含路径分隔符或为空）", name);
    }
    Ok(trimmed.to_string())
}

const PROTECTED_UNIX_ROOTS: &[&str] = &[
    "/bin",
    "/boot",
    "/dev",
    "/etc",
    "/lib",
    "/lib64",
    "/proc",
    "/root",
    "/run",
    "/sbin",
    "/sys",
    "/usr",
    "/var",
    #[cfg(target_os = "macos")]
    "/System",
    #[cfg(target_os = "macos")]
    "/Library",
];

#[cfg(any(test, target_os = "macos"))]
const ALLOWED_MACOS_VAR_SUBTREE_ROOTS: &[&str] = &["/var/folders", "/private/var/folders"];

#[cfg(any(test, target_os = "macos"))]
pub(super) fn is_allowed_macos_temp_path(candidate: &Path) -> bool {
    ALLOWED_MACOS_VAR_SUBTREE_ROOTS.iter().any(|allowed| {
        crate::path_utils::path_eq_or_starts_with_case_insensitive(
            candidate,
            Path::new(allowed),
            false,
        )
    })
}

static PROTECTED_UNIX_ROOT_PATHS: OnceLock<Vec<PathBuf>> = OnceLock::new();

fn protected_unix_root_paths() -> &'static [PathBuf] {
    PROTECTED_UNIX_ROOT_PATHS
        .get_or_init(|| {
            let mut roots: Vec<PathBuf> = Vec::with_capacity(PROTECTED_UNIX_ROOTS.len() * 2);
            for sys in PROTECTED_UNIX_ROOTS {
                let sys_p = PathBuf::from(sys);
                if !roots.iter().any(|existing| path_eq(existing, &sys_p)) {
                    roots.push(sys_p.clone());
                }
                if let Ok(canon_sys) = canonicalize_clean(&sys_p) {
                    if !roots.iter().any(|existing| path_eq(existing, &canon_sys)) {
                        roots.push(canon_sys);
                    }
                }
            }
            roots
        })
        .as_slice()
}

const PROTECTED_WINDOWS_TOP_DIRS: &[&str] = &[
    "windows",
    "program files",
    "program files (x86)",
    "programdata",
    "system volume information",
    "$recycle.bin",
];

pub(crate) fn lexical_normalize(p: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for comp in p.components() {
        match comp {
            Component::Prefix(pref) => out.push(pref.as_os_str()),
            Component::RootDir => out.push(comp.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() && !p.is_absolute() {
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

fn is_protected_windows_path_str(display_slash: &str) -> bool {
    let trimmed = display_slash.trim();
    if trimmed.is_empty() {
        return true;
    }

    // Drive-letter paths: bare drive (`C:`), drive-relative (`C:foo`), drive root (`C:/`),
    // and protected Windows system directories (`C:/Windows/...`, `C:/Program Files/...`, etc.).
    let bytes = trimmed.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let rest = &trimmed[2..];
        if rest.is_empty() || !rest.starts_with('/') {
            return true;
        }
        let mut segs: Vec<&str> = Vec::new();
        for seg in rest.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    segs.pop();
                }
                other => segs.push(other),
            }
        }
        let Some(first) = segs.first() else {
            return true;
        };
        let first_lower = first.trim_end_matches(['.', ' ']).to_ascii_lowercase();
        return PROTECTED_WINDOWS_TOP_DIRS.contains(&first_lower.as_str());
    }

    // UNC paths (`\\server`, `\\server\share`, `//server/share`, `\\?\UNC\server\share`):
    // block host and share roots while allowing subdirectories inside a share.
    if trimmed.starts_with("//") && !trimmed.starts_with("///") {
        let rest = &trimmed[2..];
        let mut segs: Vec<&str> = Vec::new();
        for seg in rest.split('/') {
            match seg {
                "" | "." => {}
                ".." => {
                    segs.pop();
                }
                other => segs.push(other),
            }
        }
        if segs.len() <= 2 {
            return true;
        }
    }

    false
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

pub fn is_protected_system_path_lexical(p: &Path) -> bool {
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    if norm_str.is_empty() || norm_str == "/" {
        return true;
    }
    if is_protected_windows_path_str(&s) {
        return true;
    }

    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    let cs = path_to_display_slash(&lex);
    let ctrim = cs.trim().trim_end_matches('/');
    if ctrim.is_empty() || ctrim == "/" {
        return true;
    }
    if is_protected_windows_path_str(&cs) {
        return true;
    }
    #[cfg(target_os = "macos")]
    if is_allowed_macos_temp_path(&lex) {
        return false;
    }
    PROTECTED_UNIX_ROOTS
        .iter()
        .any(|sys| path_eq_or_starts_with(&lex, Path::new(sys)))
}

fn is_protected_candidate_path(candidate: &Path) -> bool {
    let cs = path_to_display_slash(candidate);
    let ctrim = cs.trim().trim_end_matches('/');
    if ctrim.is_empty() || ctrim == "/" {
        return true;
    }
    if is_protected_windows_path_str(&cs) {
        return true;
    }
    #[cfg(target_os = "macos")]
    if is_allowed_macos_temp_path(candidate) {
        return false;
    }
    protected_unix_root_paths()
        .iter()
        .any(|sys_p| path_eq_or_starts_with(candidate, sys_p))
}

pub(super) fn is_protected_canonical_path(p: &Path) -> bool {
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    if norm_str.is_empty() || norm_str == "/" {
        return true;
    }
    if is_protected_windows_path_str(&s) {
        return true;
    }
    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    is_protected_candidate_path(&lex)
}

pub fn is_protected_system_path(p: &Path) -> bool {
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    if norm_str.is_empty() || norm_str == "/" {
        return true;
    }
    if is_protected_windows_path_str(&s) {
        return true;
    }

    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    let canon = resolve_best_effort_canonical(&clean_p);

    is_protected_candidate_path(&lex) || is_protected_candidate_path(&canon)
}

pub(crate) fn is_in_data_dir_lexical(data_dir: Option<&Path>, p: &Path) -> bool {
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(p));
    let clean_dd = lexical_normalize(&strip_windows_verbatim_prefix(data_dir));
    !clean_dd.as_os_str().is_empty() && path_eq_or_starts_with(&clean_p, &clean_dd)
}

pub fn is_in_data_dir_path(data_dir: Option<&Path>, p: &Path) -> bool {
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_windows_verbatim_prefix(p));
    let clean_dd = lexical_normalize(&strip_windows_verbatim_prefix(data_dir));
    if !clean_dd.as_os_str().is_empty() && path_eq_or_starts_with(&clean_p, &clean_dd) {
        return true;
    }
    if let Ok(canon_dd) = canonicalize_clean(&clean_dd) {
        if path_eq_or_starts_with(&clean_p, &canon_dd) {
            return true;
        }
    }
    false
}

pub(crate) fn is_ancestor_of_data_dir_path(data_dir: Option<&Path>, p: &Path) -> bool {
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_trailing_separators(&strip_windows_verbatim_prefix(
        p,
    )));
    if clean_p.as_os_str().is_empty() {
        return false;
    }
    let clean_dd = lexical_normalize(&strip_trailing_separators(&strip_windows_verbatim_prefix(
        data_dir,
    )));
    if clean_dd.as_os_str().is_empty() {
        return false;
    }
    let canon_p = resolve_best_effort_canonical(&clean_p);
    let canon_dd = resolve_best_effort_canonical(&clean_dd);

    for dd_cand in [&clean_dd, &canon_dd] {
        for p_cand in [&clean_p, &canon_p] {
            if !p_cand.as_os_str().is_empty() && path_strictly_within(dd_cand, p_cand) {
                return true;
            }
        }
    }
    false
}

pub(crate) fn overlaps_data_dir_path(data_dir: Option<&Path>, p: &Path) -> bool {
    if is_in_data_dir_path(data_dir, p) || is_ancestor_of_data_dir_path(data_dir, p) {
        return true;
    }
    let Some(data_dir) = data_dir else {
        return false;
    };
    let clean_p = lexical_normalize(&strip_trailing_separators(&strip_windows_verbatim_prefix(
        p,
    )));
    if clean_p.as_os_str().is_empty() {
        return false;
    }
    let clean_dd = lexical_normalize(&strip_trailing_separators(&strip_windows_verbatim_prefix(
        data_dir,
    )));
    if clean_dd.as_os_str().is_empty() {
        return false;
    }
    let canon_p = resolve_best_effort_canonical(&clean_p);
    let canon_dd = resolve_best_effort_canonical(&clean_dd);

    for dd_cand in [&clean_dd, &canon_dd] {
        if path_eq_or_starts_with(&canon_p, dd_cand) {
            return true;
        }
    }
    false
}

pub(super) fn has_parent_dir_component(trimmed: &str) -> bool {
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
            let trimmed = match bytes.iter().rposition(|&b| b != b'/') {
                Some(last_non_slash) => &bytes[..=last_non_slash],
                None if !bytes.is_empty() => &bytes[..1],
                None => bytes,
            };
            return PathBuf::from(std::ffi::OsStr::from_bytes(trimmed));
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
