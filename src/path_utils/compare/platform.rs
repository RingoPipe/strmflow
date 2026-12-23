#[cfg(not(any(windows, target_os = "macos")))]
use super::super::windows_io::strip_windows_verbatim_prefix;
#[cfg(any(windows, target_os = "macos"))]
use super::case_insensitive::{
    path_eq_case_insensitive, path_eq_or_starts_with_case_insensitive,
    path_strictly_within_case_insensitive,
};
use std::path::Path;

/// Returns `true` if `candidate` equals `prefix` or starts with `prefix`, using platform-aware
/// case sensitivity and normalizing Windows verbatim/device prefixes.
pub fn path_eq_or_starts_with(candidate: &Path, prefix: &Path) -> bool {
    #[cfg(windows)]
    {
        path_eq_or_starts_with_case_insensitive(candidate, prefix, true)
    }
    #[cfg(target_os = "macos")]
    {
        path_eq_or_starts_with_case_insensitive(candidate, prefix, false)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let clean_candidate = strip_windows_verbatim_prefix(candidate);
        let clean_prefix = strip_windows_verbatim_prefix(prefix);
        if clean_prefix.as_os_str().is_empty() {
            return clean_candidate.as_os_str().is_empty();
        }
        clean_candidate == clean_prefix || clean_candidate.starts_with(&clean_prefix)
    }
}

/// Returns `true` if `a` and `b` denote the same path under platform-aware case sensitivity,
/// normalizing Windows verbatim/device prefixes before component comparison.
pub fn path_eq(a: &Path, b: &Path) -> bool {
    #[cfg(windows)]
    {
        path_eq_case_insensitive(a, b, true)
    }
    #[cfg(target_os = "macos")]
    {
        path_eq_case_insensitive(a, b, false)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        strip_windows_verbatim_prefix(a) == strip_windows_verbatim_prefix(b)
    }
}

/// Returns `true` if `candidate` is strictly underneath `ancestor` (never equal to `ancestor`),
/// using platform-aware case sensitivity and normalizing Windows verbatim/device prefixes.
pub fn path_strictly_within(candidate: &Path, ancestor: &Path) -> bool {
    #[cfg(windows)]
    {
        path_strictly_within_case_insensitive(candidate, ancestor, true)
    }
    #[cfg(target_os = "macos")]
    {
        path_strictly_within_case_insensitive(candidate, ancestor, false)
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let clean_candidate = strip_windows_verbatim_prefix(candidate);
        let clean_ancestor = strip_windows_verbatim_prefix(ancestor);
        !clean_ancestor.as_os_str().is_empty()
            && clean_candidate.starts_with(&clean_ancestor)
            && clean_candidate != clean_ancestor
    }
}
