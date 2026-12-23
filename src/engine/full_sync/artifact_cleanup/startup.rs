use super::roots::collect_task_strm_roots;
use super::sweep::{cleanup_single_strm_root, StrmArtifactCleanupReport};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::SyncTask;
use std::path::PathBuf;
use std::sync::Arc;

/// Cleans orphaned STRM artifacts per root while holding that root's `strm_dir_locks`
/// guard so cleanup never races with active sync temp files.
pub(in crate::engine::full_sync) async fn cleanup_orphaned_strm_artifacts_locked(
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
pub(in crate::engine::full_sync) fn spawn_startup_strm_artifact_cleanup(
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
