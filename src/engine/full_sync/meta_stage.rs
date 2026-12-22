use crate::job_control::JobControl;
use crate::metadata::{is_paired_to_stem, is_subtitle_file};
use crate::models::DownstreamChangeEvent;
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

pub(in crate::engine) const META_STAGE_DIR_PREFIX: &str = ".strmflow_stage_";

pub(super) fn compact_meta_stage_dir_name() -> String {
    format!(
        "{}{}",
        META_STAGE_DIR_PREFIX,
        crate::path_utils::compact_temp_token()
    )
}

pub(super) fn remove_stage_dir_with_retry(dir: &Path) {
    let io_dir = crate::path_utils::to_windows_io_path(dir);
    // On Unix (ENOTEMPTY) or Windows (ERROR_SHARING_VIOLATION), aborted child tasks
    // may still be closing or unlinking files in spawn_blocking. Retry briefly off
    // the Tokio worker thread until handles are released.
    for attempt in 0..10u32 {
        match std::fs::remove_dir_all(io_dir.as_ref()) {
            Ok(()) => return,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) if attempt < 9 => {
                let delay_ms = (5u64 << attempt.min(5)).min(50);
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
            }
            Err(e) => {
                tracing::warn!(
                    path = %dir.display(),
                    error = %e,
                    "Failed to remove metadata staging directory after retries"
                );
                return;
            }
        }
    }
}

pub(super) struct StagedMetaMove {
    pub(super) orig_idx: usize,
    pub(super) staged_path: PathBuf,
    pub(super) final_dst: PathBuf,
    pub(super) rel_path: String,
    pub(super) require_existing_parent: bool,
    pub(super) event: DownstreamChangeEvent,
}

pub(in crate::engine) struct StagedMetaDownloadBatch {
    pub(super) stage_guard: Option<StageDirGuard>,
    pub(super) orig_len: usize,
    pub(super) ready_moves: Vec<StagedMetaMove>,
    pub(in crate::engine) errors: Vec<String>,
    pub(in crate::engine) was_cancelled: bool,
}

impl StagedMetaDownloadBatch {
    pub(in crate::engine) async fn cleanup_async(&mut self) {
        if let Some(mut guard) = self.stage_guard.take() {
            guard.cleanup_async().await;
        }
    }

    /// Drops staged moves whose target parent directory was deleted concurrently while
    /// `strm_dir_locks` was released, and clears `require_existing_parent` on surviving moves so
    /// subsequent local deletes in the same commit phase (such as `clean_empty_folders`) do not
    /// prevent committing valid staged metadata.
    pub(in crate::engine) async fn prune_concurrently_deleted_parents(&mut self) -> Result<()> {
        let needs_check = self
            .ready_moves
            .iter()
            .any(|item| item.require_existing_parent);
        if !needs_check {
            return Ok(());
        }
        let checks: Vec<(bool, Option<PathBuf>)> = self
            .ready_moves
            .iter()
            .map(|item| {
                (
                    item.require_existing_parent,
                    item.final_dst.parent().map(Path::to_path_buf),
                )
            })
            .collect();
        let keep_flags = tokio::task::spawn_blocking(move || {
            checks
                .into_iter()
                .map(|(require_existing, parent_opt)| {
                    if !require_existing {
                        return true;
                    }
                    parent_opt.is_none_or(|p| crate::path_utils::to_windows_io_path(&p).is_dir())
                })
                .collect::<Vec<bool>>()
        })
        .await
        .map_err(|e| anyhow!("检查暂存元数据目标父目录任务异常: {}", e))?;

        let mut kept = Vec::with_capacity(self.ready_moves.len());
        for (mut item, keep) in self.ready_moves.drain(..).zip(keep_flags) {
            if keep {
                item.require_existing_parent = false;
                kept.push(item);
            } else {
                tracing::info!(
                    dst = %item.final_dst.display(),
                    rel_path = %item.rel_path,
                    "Skipped committing staged metadata because target parent directory was deleted concurrently"
                );
            }
        }
        self.ready_moves = kept;
        Ok(())
    }

    #[cfg(test)]
    pub(in crate::engine) fn new_for_test(
        stage_dir: PathBuf,
        ready_moves: Vec<(usize, PathBuf, PathBuf, String, DownstreamChangeEvent)>,
    ) -> Self {
        let orig_len = ready_moves.len();
        let moves = ready_moves
            .into_iter()
            .map(
                |(orig_idx, staged_path, final_dst, rel_path, event)| StagedMetaMove {
                    orig_idx,
                    staged_path,
                    final_dst,
                    rel_path,
                    require_existing_parent: false,
                    event,
                },
            )
            .collect();
        Self {
            stage_guard: Some(StageDirGuard::new(stage_dir)),
            orig_len,
            ready_moves: moves,
            errors: Vec::new(),
            was_cancelled: false,
        }
    }
}

pub(super) fn is_doomed_by_paired_strm_gc(
    dst: &Path,
    planned_delete_strms: &[PathBuf],
    protect_subs: bool,
) -> bool {
    if planned_delete_strms.is_empty() {
        return false;
    }
    let (Some(dst_parent), Some(dst_fname)) =
        (dst.parent(), dst.file_name().and_then(|name| name.to_str()))
    else {
        return false;
    };
    if protect_subs && is_subtitle_file(dst_fname) {
        return false;
    }
    planned_delete_strms.iter().any(|strm_path| {
        let Some(strm_parent) = strm_path.parent() else {
            return false;
        };
        if !crate::path_utils::path_eq(dst_parent, strm_parent) {
            return false;
        }
        strm_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| is_paired_to_stem(dst_fname, stem))
    })
}

pub(in crate::engine) struct StageDirGuard {
    dir: Option<PathBuf>,
}

impl StageDirGuard {
    pub(in crate::engine) fn new(dir: PathBuf) -> Self {
        Self { dir: Some(dir) }
    }

    async fn cleanup_async(&mut self) {
        if let Some(dir) = self.dir.take() {
            let _ = tokio::task::spawn_blocking(move || remove_stage_dir_with_retry(&dir)).await;
        }
    }
}

impl Drop for StageDirGuard {
    fn drop(&mut self) {
        if let Some(dir) = self.dir.take() {
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn_blocking(move || remove_stage_dir_with_retry(&dir));
            } else {
                remove_stage_dir_with_retry(&dir);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum StagedMoveOutcome {
    Moved,
    SkippedDeletedParent,
}

pub(super) fn move_staged_file(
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
