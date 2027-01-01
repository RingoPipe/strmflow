#[cfg(test)]
use super::tracking::record_count_surviving_call;
use std::collections::HashSet;
use std::path::Path;
use walkdir::WalkDir;

const MAX_SURVIVING_WALK_DEPTH: usize = 64;

fn is_real_directory(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink())
}

pub(in crate::metadata) fn is_ignored_aux_dirname(name: &str) -> bool {
    name.eq_ignore_ascii_case("trailers")
        || name.eq_ignore_ascii_case("extras")
        || name.eq_ignore_ascii_case("sample")
}

fn is_ignored_auxiliary_subdir(dir: &Path, entry: &walkdir::DirEntry) -> bool {
    if entry.file_type().is_dir() && entry.path() != dir {
        let dn = entry.file_name().to_string_lossy();
        if is_ignored_aux_dirname(&dn) {
            return true;
        }
    }
    false
}

fn is_strm_file_entry(entry: &walkdir::DirEntry) -> bool {
    entry.file_type().is_file()
        && entry
            .path()
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case("strm"))
}

/// Counts surviving main `.strm` files inside `dir` (recursively), stopping once `limit`
/// files are found when `limit` is `Some(max)`. Ignores `trailers/`, `extras/`, and
/// `sample/` subdirectories.
#[must_use]
pub fn count_surviving_main_strms_up_to(dir: &Path, limit: Option<usize>) -> usize {
    #[cfg(test)]
    record_count_surviving_call(dir);
    if limit == Some(0) || !is_real_directory(dir) {
        return 0;
    }
    let mut count = 0usize;
    for entry in WalkDir::new(dir)
        .max_depth(MAX_SURVIVING_WALK_DEPTH)
        .into_iter()
        .filter_entry(|e| !is_ignored_auxiliary_subdir(dir, e))
        .flatten()
    {
        if is_strm_file_entry(&entry) {
            count += 1;
            if let Some(max) = limit {
                if count >= max {
                    break;
                }
            }
        }
    }
    count
}

/// Counts surviving main `.strm` files inside `dir` (recursively),
/// ignoring `trailers/` subfolder so trailer `.strm` files never block folder GC.
#[must_use]
pub fn count_surviving_main_strms(dir: &Path) -> usize {
    count_surviving_main_strms_up_to(dir, None)
}

/// Early-exit check returning `true` on the first surviving main `.strm` file inside `dir`,
/// ignoring `trailers/`, `extras/`, and `sample/` subdirectories.
#[must_use]
pub fn has_surviving_main_strm(dir: &Path) -> bool {
    has_any_surviving_main_strm(dir)
}

/// Short-circuits on the first surviving non-auxiliary `.strm` file inside `dir`.
#[must_use]
pub fn has_any_surviving_main_strm(dir: &Path) -> bool {
    has_surviving_main_strm_excluding(dir, None)
}

pub(in crate::metadata) fn has_surviving_main_strm_excluding(
    dir: &Path,
    exclude_path: Option<&Path>,
) -> bool {
    if !is_real_directory(dir) {
        return false;
    }
    for entry in WalkDir::new(dir)
        .max_depth(MAX_SURVIVING_WALK_DEPTH)
        .into_iter()
        .filter_entry(|e| !is_ignored_auxiliary_subdir(dir, e))
        .flatten()
    {
        if is_strm_file_entry(&entry) {
            if let Some(excluded) = exclude_path {
                if entry.path() == excluded {
                    continue;
                }
            }
            return true;
        }
    }
    false
}

pub(in crate::metadata) fn has_surviving_main_strm_excluding_set(
    dir: &Path,
    excluded: &HashSet<&Path>,
) -> bool {
    if !is_real_directory(dir) {
        return false;
    }
    for entry in WalkDir::new(dir)
        .max_depth(MAX_SURVIVING_WALK_DEPTH)
        .into_iter()
        .filter_entry(|e| !is_ignored_auxiliary_subdir(dir, e))
        .flatten()
    {
        if is_strm_file_entry(&entry) {
            if !excluded.is_empty() && excluded.contains(entry.path()) {
                continue;
            }
            return true;
        }
    }
    false
}
