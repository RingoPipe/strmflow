use crate::job_control::JobControl;
use anyhow::{bail, Result};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::engine::full_sync) enum StagedMoveOutcome {
    Moved,
    SkippedDeletedParent,
}

pub(in crate::engine::full_sync) fn move_staged_file(
    src: &Path,
    dst: &Path,
    require_existing_parent: bool,
    ctrl: Option<&JobControl>,
) -> Result<StagedMoveOutcome> {
    if ctrl.is_some_and(JobControl::is_cancelled) {
        bail!("任务已取消");
    }
    if let Some(parent) = dst.parent() {
        if require_existing_parent {
            let io_parent = crate::path_utils::to_windows_io_path(parent);
            if !io_parent.is_dir() {
                return Ok(StagedMoveOutcome::SkippedDeletedParent);
            }
        } else {
            crate::path_utils::create_dir_all_inheriting_perms(parent)?;
        }
        crate::path_utils::sync_file_path_perms_from_parent(src, parent);
    }
    let io_src = crate::path_utils::to_windows_io_path(src);
    let io_dst = crate::path_utils::to_windows_io_path(dst);
    match std::fs::rename(io_src.as_ref(), io_dst.as_ref()) {
        Ok(()) => Ok(StagedMoveOutcome::Moved),
        Err(_) => {
            // Re-check before falling back to `atomic_copy_file` (which creates missing parents)
            // so a parent directory deleted concurrently between the initial check and rename is
            // never recreated.
            if require_existing_parent
                && dst
                    .parent()
                    .is_some_and(|p| !crate::path_utils::to_windows_io_path(p).is_dir())
            {
                return Ok(StagedMoveOutcome::SkippedDeletedParent);
            }
            crate::metadata_transfer::atomic_copy_file(src, dst, ctrl)?;
            let _ = std::fs::remove_file(io_src.as_ref());
            Ok(StagedMoveOutcome::Moved)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_staged_file_honors_cancellation_and_parent_creation_modes() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("staged.nfo");
        std::fs::write(&src, b"<movie/>").unwrap();

        let cancelled = JobControl::new();
        cancelled.cancel();
        let dst_cancel = tmp.path().join("cancel.nfo");
        let err = move_staged_file(&src, &dst_cancel, false, Some(&cancelled)).unwrap_err();
        assert!(err.to_string().contains("任务已取消"));
        assert!(src.exists());
        assert!(!dst_cancel.exists());

        let missing_parent_dst = tmp.path().join("deleted_parent").join("movie.nfo");
        let outcome = move_staged_file(&src, &missing_parent_dst, true, None).unwrap();
        assert_eq!(outcome, StagedMoveOutcome::SkippedDeletedParent);
        assert!(!missing_parent_dst.parent().unwrap().exists());
        assert!(src.exists());

        let created_parent_dst = tmp.path().join("new_parent").join("movie.nfo");
        let moved = move_staged_file(&src, &created_parent_dst, false, None).unwrap();
        assert_eq!(moved, StagedMoveOutcome::Moved);
        assert!(!src.exists());
        assert_eq!(std::fs::read(&created_parent_dst).unwrap(), b"<movie/>");
    }
}
