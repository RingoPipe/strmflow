use super::super::windows_io::strip_windows_verbatim_prefix;
use std::path::{Component, Path};

/// Compares two OS path components case-insensitively, optionally stripping Windows trailing dots
/// and spaces on normal path segments.
pub fn component_eq_case_insensitive(
    a: Component<'_>,
    b: Component<'_>,
    strip_trailing_dots_spaces: bool,
) -> bool {
    match (a, b) {
        (Component::RootDir, Component::RootDir)
        | (Component::CurDir, Component::CurDir)
        | (Component::ParentDir, Component::ParentDir) => true,
        (Component::Prefix(pa), Component::Prefix(pb)) => {
            pa.as_os_str().to_string_lossy().to_lowercase()
                == pb.as_os_str().to_string_lossy().to_lowercase()
        }
        (Component::Normal(na), Component::Normal(nb)) => {
            let sa = na.to_string_lossy();
            let sb = nb.to_string_lossy();
            let (ta, tb) = if strip_trailing_dots_spaces {
                (
                    sa.trim_end_matches(['.', ' ']),
                    sb.trim_end_matches(['.', ' ']),
                )
            } else {
                (sa.as_ref(), sb.as_ref())
            };
            ta.to_lowercase() == tb.to_lowercase()
        }
        _ => false,
    }
}

/// Returns `true` if `candidate` equals `prefix` or starts with `prefix` under case-insensitive
/// component comparison, after stripping any Windows verbatim/device prefixes.
pub fn path_eq_or_starts_with_case_insensitive(
    candidate: &Path,
    prefix: &Path,
    strip_trailing_dots_spaces: bool,
) -> bool {
    let clean_candidate = strip_windows_verbatim_prefix(candidate);
    let clean_prefix = strip_windows_verbatim_prefix(prefix);
    if clean_prefix.as_os_str().is_empty() {
        return clean_candidate.as_os_str().is_empty();
    }
    let mut cand_comps = clean_candidate.components();
    for pref_comp in clean_prefix.components() {
        let Some(cand_comp) = cand_comps.next() else {
            return false;
        };
        if !component_eq_case_insensitive(cand_comp, pref_comp, strip_trailing_dots_spaces) {
            return false;
        }
    }
    true
}

#[cfg(any(test, windows, target_os = "macos"))]
pub(in super::super) fn path_eq_case_insensitive(
    a: &Path,
    b: &Path,
    strip_trailing_dots_spaces: bool,
) -> bool {
    let clean_a = strip_windows_verbatim_prefix(a);
    let clean_b = strip_windows_verbatim_prefix(b);
    let mut comps_a = clean_a.components();
    let mut comps_b = clean_b.components();
    loop {
        match (comps_a.next(), comps_b.next()) {
            (Some(ca), Some(cb)) => {
                if !component_eq_case_insensitive(ca, cb, strip_trailing_dots_spaces) {
                    return false;
                }
            }
            (None, None) => return true,
            _ => return false,
        }
    }
}

#[cfg(any(test, windows, target_os = "macos"))]
pub(in super::super) fn path_strictly_within_case_insensitive(
    candidate: &Path,
    ancestor: &Path,
    strip_trailing_dots_spaces: bool,
) -> bool {
    let clean_candidate = strip_windows_verbatim_prefix(candidate);
    let clean_ancestor = strip_windows_verbatim_prefix(ancestor);
    if clean_ancestor.as_os_str().is_empty() {
        return false;
    }
    let mut cand_comps = clean_candidate.components();
    for anc_comp in clean_ancestor.components() {
        let Some(cand_comp) = cand_comps.next() else {
            return false;
        };
        if !component_eq_case_insensitive(cand_comp, anc_comp, strip_trailing_dots_spaces) {
            return false;
        }
    }
    cand_comps.next().is_some()
}
