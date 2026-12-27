use super::normalize::{lexical_normalize, path_to_display_slash, resolve_best_effort_canonical};
use crate::path_utils::{
    canonicalize_clean, has_windows_unc_device_prefix, path_eq, path_eq_or_starts_with,
    strip_windows_verbatim_prefix,
};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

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
    #[cfg(target_os = "macos")]
    "/private/etc",
    #[cfg(target_os = "macos")]
    "/private/var",
];

#[cfg(any(test, target_os = "macos"))]
const ALLOWED_MACOS_VAR_SUBTREE_ROOTS: &[&str] = &["/var/folders", "/private/var/folders"];

#[cfg(any(test, target_os = "macos"))]
pub(in crate::path_confinement) fn is_allowed_macos_temp_path(candidate: &Path) -> bool {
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

fn is_windows_device_or_nt_namespace(p: &Path) -> bool {
    let raw = p.to_string_lossy();
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let slash = trimmed.replace('\\', "/");
    let lower = slash.to_ascii_lowercase();
    if lower == "/??" || lower.starts_with("/??/") {
        return true;
    }
    // Reject all Win32 device namespace paths (`\\.\`, `//./`, and mixed-slash variants)
    // unconditionally; canonicalization only emits `\\?\`, never `\\.\`.
    if lower == "//." || lower.starts_with("//./") {
        return true;
    }
    if let Some(rest) = lower.strip_prefix("//?/") {
        let has_standard_prefix = trimmed.starts_with(r"\\?\") || trimmed.starts_with("//?/");
        if !has_standard_prefix {
            return true;
        }
        if rest.split('/').any(|seg| seg == "..") {
            return true;
        }
        let bytes = rest.as_bytes();
        let is_drive_target = bytes.len() >= 2
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes.len() == 2 || bytes[2] == b'/');
        let is_unc_target = has_windows_unc_device_prefix(trimmed)
            && trimmed.get(8..).is_some_and(|unc_rest| {
                !unc_rest.is_empty() && !unc_rest.starts_with('\\') && !unc_rest.starts_with('/')
            });
        #[cfg(not(windows))]
        let is_unix_verbatim_target =
            rest.starts_with('/') && rest != "/??" && !rest.starts_with("/??/");
        #[cfg(windows)]
        let is_unix_verbatim_target = false;
        return !(is_drive_target || is_unc_target || is_unix_verbatim_target);
    }
    false
}

fn is_protected_display_str(p: &Path) -> bool {
    if is_windows_device_or_nt_namespace(p) {
        return true;
    }
    let s = path_to_display_slash(p);
    let norm_str = s.trim().trim_end_matches('/');
    norm_str.is_empty() || norm_str == "/" || is_protected_windows_path_str(&s)
}

pub fn is_protected_system_path_lexical(p: &Path) -> bool {
    if is_protected_display_str(p) {
        return true;
    }

    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    if is_protected_display_str(&lex) {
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
    if is_protected_display_str(candidate) {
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

pub(in crate::path_confinement) fn is_protected_canonical_path(p: &Path) -> bool {
    if is_protected_display_str(p) {
        return true;
    }
    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    is_protected_candidate_path(&lex)
}

pub fn is_protected_system_path(p: &Path) -> bool {
    if is_protected_display_str(p) {
        return true;
    }

    let clean_p = strip_windows_verbatim_prefix(p);
    let lex = lexical_normalize(&clean_p);
    let canon = resolve_best_effort_canonical(&clean_p);

    is_protected_candidate_path(&lex) || is_protected_candidate_path(&canon)
}
