use super::meta_stage::META_STAGE_DIR_PREFIX;
use crate::engine::locks::StrmDirLockManager;
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::SyncTask;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct StrmArtifactCleanupReport {
    pub removed_stage_dirs: usize,
    pub removed_tmp_files: usize,
}

/// Deduplicates and prunes nested STRM root paths so ancestor roots subsume descendants.
fn resolve_best_effort_strm_root(path: &Path) -> PathBuf {
    if let Ok(canon) = crate::path_utils::canonicalize_clean(path) {
        return canon;
    }
    let mut cur = path;
    let mut tail = Vec::new();
    while let Some(name) = cur.file_name() {
        tail.push(name.to_os_string());
        match cur.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                if let Ok(canon) = crate::path_utils::canonicalize_clean(parent) {
                    let mut out = canon;
                    for seg in tail.into_iter().rev() {
                        out.push(seg);
                    }
                    return out;
                }
                cur = parent;
            }
            _ => break,
        }
    }
    path.to_path_buf()
}

fn dedupe_and_prune_strm_roots(candidates: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut keyed: Vec<(String, PathBuf)> = candidates
        .into_iter()
        .filter_map(|path| {
            let resolved = resolve_best_effort_strm_root(&path);
            let key = SyncCoordinator::normalize_strm_dir_key(&resolved);
            if key.is_empty() {
                None
            } else {
                Some((key, path))
            }
        })
        .collect();
    keyed.sort_by(|(ka, _), (kb, _)| ka.len().cmp(&kb.len()).then_with(|| ka.cmp(kb)));

    let mut kept_keys: Vec<String> = Vec::with_capacity(keyed.len());
    let mut kept_paths: Vec<PathBuf> = Vec::with_capacity(keyed.len());
    for (key, path) in keyed {
        if !kept_keys
            .iter()
            .any(|ancestor| StrmDirLockManager::paths_overlap(ancestor, &key))
        {
            kept_keys.push(key);
            kept_paths.push(path);
        }
    }
    kept_paths
}

/// Collects deduplicated, non-nested STRM root directories configured across sync tasks,
/// including `folder_mappings[*].strm_sub_dir` overrides.
pub fn collect_task_strm_roots(tasks: &[SyncTask]) -> Vec<PathBuf> {
    let mut raw_roots = Vec::new();
    for task in tasks {
        raw_roots.extend(SyncCoordinator::collect_task_strm_roots(task));
    }
    dedupe_and_prune_strm_roots(raw_roots)
}

fn cleanup_single_strm_root(root: &Path, ctrl: Option<&JobControl>) -> StrmArtifactCleanupReport {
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

/// Cleans orphaned STRM artifacts per root while holding that root's `strm_dir_locks`
/// guard so cleanup never races with active sync temp files.
pub(super) async fn cleanup_orphaned_strm_artifacts_locked(
    coord: &SyncCoordinator,
    roots: &[PathBuf],
    ctrl: Option<Arc<JobControl>>,
) -> StrmArtifactCleanupReport {
    let mut report = StrmArtifactCleanupReport::default();
    for root in roots {
        if coord.is_shutting_down() || ctrl.as_ref().is_some_and(|c| c.is_cancelled()) {
            break;
        }
        let guard = match coord
            .lock_for_strm_dirs_cancellable(std::slice::from_ref(root), ctrl.as_deref())
            .await
        {
            Ok(guard) => guard,
            Err(_) => break,
        };
        let root_owned = root.clone();
        let ctrl_bg = ctrl.clone();
        match tokio::task::spawn_blocking(move || {
            cleanup_single_strm_root(&root_owned, ctrl_bg.as_deref())
        })
        .await
        {
            Ok(sub) => {
                report.removed_stage_dirs += sub.removed_stage_dirs;
                report.removed_tmp_files += sub.removed_tmp_files;
            }
            Err(err) => {
                tracing::warn!(
                    root = %root.display(),
                    error = %err,
                    "Background startup STRM artifact cleanup task failed"
                );
            }
        }
        drop(guard);
    }
    report
}

/// Spawns a tracked background startup task to resolve task STRM roots and clean orphaned
/// staging directories and atomic temp files without blocking HTTP server startup.
pub(super) fn spawn_startup_strm_artifact_cleanup(
    coord: &SyncCoordinator,
    tasks: Vec<SyncTask>,
) -> bool {
    if tasks.is_empty() {
        return false;
    }
    let coord_bg = coord.clone();
    coord.spawn_background_task(async move {
        let shutdown_ctrl = coord_bg.shutdown_linked_control();
        if shutdown_ctrl.control().is_cancelled() {
            return;
        }
        let roots = match tokio::task::spawn_blocking(move || collect_task_strm_roots(&tasks)).await
        {
            Ok(roots) => roots,
            Err(err) => {
                tracing::warn!(
                    error = %err,
                    "Failed to resolve task STRM roots for background startup cleanup"
                );
                return;
            }
        };
        if roots.is_empty() {
            return;
        }
        let report = coord_bg
            .cleanup_orphaned_strm_artifacts_locked(&roots, Some(shutdown_ctrl.control_arc()))
            .await;
        if report.removed_stage_dirs > 0 || report.removed_tmp_files > 0 {
            tracing::info!(
                stage_dirs = report.removed_stage_dirs,
                tmp_files = report.removed_tmp_files,
                "Completed background startup STRM artifact cleanup"
            );
        }
    })
}
