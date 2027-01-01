use super::stage_dir::StageDirGuard;
use crate::models::DownstreamChangeEvent;
use anyhow::{anyhow, Result};
use std::path::{Path, PathBuf};

pub(in crate::engine::full_sync) struct StagedMetaMove {
    pub(in crate::engine::full_sync) orig_idx: usize,
    pub(in crate::engine::full_sync) staged_path: PathBuf,
    pub(in crate::engine::full_sync) final_dst: PathBuf,
    pub(in crate::engine::full_sync) rel_path: String,
    pub(in crate::engine::full_sync) require_existing_parent: bool,
    pub(in crate::engine::full_sync) event: DownstreamChangeEvent,
}

pub(in crate::engine) struct StagedMetaDownloadBatch {
    pub(in crate::engine::full_sync) stage_guard: Option<StageDirGuard>,
    pub(in crate::engine::full_sync) orig_len: usize,
    pub(in crate::engine::full_sync) ready_moves: Vec<StagedMetaMove>,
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
            let mut dir_cache: std::collections::HashMap<PathBuf, bool> =
                std::collections::HashMap::new();
            checks
                .into_iter()
                .map(|(require_existing, parent_opt)| {
                    if !require_existing {
                        return true;
                    }
                    parent_opt.is_none_or(|p| {
                        *dir_cache.entry(p).or_insert_with_key(|k| {
                            crate::path_utils::to_windows_io_path(k).is_dir()
                        })
                    })
                })
                .collect::<Vec<bool>>()
        })
        .await
        .map_err(|e| anyhow!("检查暂存元数据目标父目录任务异常: {e}"))?;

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
