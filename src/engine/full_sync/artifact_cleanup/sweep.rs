use super::roots::dedupe_and_prune_strm_roots;
use crate::engine::full_sync::meta_stage::META_STAGE_DIR_PREFIX;
use crate::engine::media_migrate::MOVE_STASH_DIR_NAME;
use crate::job_control::JobControl;
use std::path::{Path, PathBuf};

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StrmArtifactCleanupReport {
    pub removed_stage_dirs: usize,
    pub removed_tmp_files: usize,
}

pub(super) fn cleanup_single_strm_root(
    root: &Path,
    ctrl: Option<&JobControl>,
) -> StrmArtifactCleanupReport {
    let mut report = StrmArtifactCleanupReport::default();
    if ctrl.is_some_and(JobControl::is_cancelled) {
        return report;
    }
    let Ok(canon) = crate::path_utils::canonicalize_clean(root) else {
        return report;
    };
    let io_canon = crate::path_utils::to_windows_io_path(&canon);
    if !io_canon.is_dir() {
        return report;
    }
    let mut iter = walkdir::WalkDir::new(io_canon.as_ref())
        .follow_links(false)
        .into_iter();
    while let Some(entry_res) = iter.next() {
        if ctrl.is_some_and(JobControl::is_cancelled) {
            break;
        }
        let entry = match entry_res {
            Ok(e) => e,
            Err(err) => {
                tracing::warn!(
                    root = %canon.display(),
                    error = %err,
                    "Failed to traverse STRM root during startup artifact cleanup"
                );
                continue;
            }
        };
        if entry.depth() == 0 {
            continue;
        }
        let fname = entry.file_name().to_string_lossy();
        let ftype = entry.file_type();
        if ftype.is_dir() && fname == MOVE_STASH_DIR_NAME {
            iter.skip_current_dir();
            continue;
        }
        if ftype.is_dir() && fname.starts_with(META_STAGE_DIR_PREFIX) {
            match std::fs::remove_dir_all(crate::path_utils::to_windows_io_path(entry.path())) {
                Ok(()) => report.removed_stage_dirs += 1,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    tracing::warn!(
                        path = %entry.path().display(),
                        error = %err,
                        "Failed to remove orphaned metadata stage directory on startup"
                    );
                }
            }
            iter.skip_current_dir();
            continue;
        }
        let is_atomic_tmp = fname.starts_with(crate::path_utils::ATOMIC_TMP_FILE_PREFIX)
            || fname.starts_with(crate::path_utils::LEGACY_ATOMIC_TMP_FILE_PREFIX);
        if ftype.is_file()
            && is_atomic_tmp
            && fname.ends_with(crate::path_utils::ATOMIC_TMP_FILE_SUFFIX)
        {
            match std::fs::remove_file(crate::path_utils::to_windows_io_path(entry.path())) {
                Ok(()) => report.removed_tmp_files += 1,
                Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                Err(err) => {
                    tracing::warn!(
                        path = %entry.path().display(),
                        error = %err,
                        "Failed to remove orphaned atomic temp file on startup"
                    );
                }
            }
        }
    }
    report
}

/// Best-effort startup cleanup for orphaned `.strmflow_stage_*` directories and
/// `.strmflow_meta_*.tmp` sibling files left behind under configured STRM roots.
pub fn cleanup_orphaned_strm_artifacts(roots: &[PathBuf]) -> StrmArtifactCleanupReport {
    let mut report = StrmArtifactCleanupReport::default();
    for root in dedupe_and_prune_strm_roots(roots.to_vec()) {
        let sub = cleanup_single_strm_root(&root, None);
        report.removed_stage_dirs += sub.removed_stage_dirs;
        report.removed_tmp_files += sub.removed_tmp_files;
    }
    report
}
