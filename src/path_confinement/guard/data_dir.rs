use super::normalize::{
    lexical_normalize, resolve_best_effort_canonical, strip_trailing_separators,
};
use crate::path_utils::{
    canonicalize_clean, path_eq_or_starts_with, path_strictly_within, strip_windows_verbatim_prefix,
};
use std::path::Path;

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
