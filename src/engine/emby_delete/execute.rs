use super::target::resolve_emby_delete_target;
use super::types::{BoundedWait, EmbyBreakerScope, EmbyDeleteOutcome, EmbyTargetResolution};
use crate::engine::SyncCoordinator;
use crate::metadata::gc_after_strm_deleted;
use crate::models::AppConfig;
use anyhow::Result;
use std::path::Path;
use std::sync::Arc;

fn remove_emby_strm_and_gc(
    candidate_exec: &Path,
    canonical_root: &Path,
    enable_gc: bool,
    protect_subs: bool,
    clean_empty: bool,
) -> (EmbyDeleteOutcome, Option<String>) {
    let meta = match std::fs::symlink_metadata(candidate_exec) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (EmbyDeleteOutcome::NotFound, None);
        }
        Err(e) => {
            return (
                EmbyDeleteOutcome::IoError {
                    operation: "symlink_metadata",
                    message: e.to_string(),
                },
                None,
            );
        }
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return (EmbyDeleteOutcome::Rejected, None);
    }
    let canonical_strm = match crate::path_utils::canonicalize_clean(candidate_exec) {
        Ok(path) => path,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return (EmbyDeleteOutcome::NotFound, None);
        }
        Err(e) => {
            return (
                EmbyDeleteOutcome::IoError {
                    operation: "canonicalize",
                    message: e.to_string(),
                },
                None,
            );
        }
    };
    if !canonical_strm.is_file()
        || !crate::path_utils::path_strictly_within(&canonical_strm, canonical_root)
    {
        return (EmbyDeleteOutcome::Rejected, None);
    }
    match std::fs::remove_file(&canonical_strm) {
        Ok(()) => {
            let gc_err = if enable_gc {
                gc_after_strm_deleted(
                    canonical_root,
                    &canonical_strm,
                    protect_subs,
                    clean_empty,
                    false,
                )
                .err()
                .map(|err| err.to_string())
            } else {
                None
            };
            (EmbyDeleteOutcome::Deleted(canonical_strm), gc_err)
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (EmbyDeleteOutcome::NotFound, None),
        Err(e) => (
            EmbyDeleteOutcome::IoError {
                operation: "remove_file",
                message: e.to_string(),
            },
            None,
        ),
    }
}

impl SyncCoordinator {
    /// Executes a task-aware, lock-serialized, circuit-breaker-guarded STRM deletion for
    /// inbound Emby `library.deleted` webhooks.
    pub async fn handle_emby_strm_delete(
        &self,
        cfg: &AppConfig,
        candidate: &Path,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
    ) -> Result<EmbyDeleteOutcome> {
        if self.is_shutting_down() {
            return Ok(EmbyDeleteOutcome::ShuttingDown);
        }
        let tasks = match self.db.list_tasks().await {
            Ok(tasks) => tasks,
            Err(err) => {
                self.emit_log(
                    "WARN",
                    "DeleteGuard",
                    format!("读取同步任务列表失败，已中止 Emby 删除同步: {}", err),
                );
                return Err(err);
            }
        };
        let cfg_bg = cfg.clone();
        let cand_bg = candidate.to_path_buf();
        let resolution = match self
            .run_emby_blocking(
                blocking_fs_semaphore,
                "resolve_target_permit",
                "resolve_target",
                "解析 Emby 删除路径任务异常",
                move || resolve_emby_delete_target(&cand_bg, &cfg_bg, &tasks),
            )
            .await?
        {
            BoundedWait::Ready(resolution) => resolution,
            BoundedWait::Outcome(early) => return Ok(early),
        };

        let matched = match resolution {
            EmbyTargetResolution::Matched(m) => m,
            EmbyTargetResolution::NotFound => return Ok(EmbyDeleteOutcome::NotFound),
            EmbyTargetResolution::Rejected => return Ok(EmbyDeleteOutcome::Rejected),
            EmbyTargetResolution::IoError { operation, message } => {
                self.emit_log(
                    "WARN",
                    "DeleteGuard",
                    format!(
                        "解析 Emby 删除目标时发生文件系统 I/O 错误 ({}, {}): {}",
                        operation,
                        candidate.display(),
                        message
                    ),
                );
                return Ok(EmbyDeleteOutcome::IoError { operation, message });
            }
        };

        let mut lock_dirs = vec![matched.raw_root.clone()];
        if !crate::path_utils::path_eq(&matched.raw_root, &matched.canonical_root) {
            lock_dirs.push(matched.canonical_root.clone());
        }
        let fs_guard = match self.lock_emby_strm_dirs_bounded(&lock_dirs).await? {
            BoundedWait::Ready(guard) => Arc::new(guard),
            BoundedWait::Outcome(early) => return Ok(early),
        };

        let breaker_scope = EmbyBreakerScope::from_match(&matched, cfg);
        if let Some(early_outcome) = self
            .check_emby_circuit_breaker(
                &breaker_scope,
                &matched.canonical_strm,
                blocking_fs_semaphore,
            )
            .await?
        {
            return Ok(early_outcome);
        }

        let (enable_gc, protect_subs, clean_empty) = match matched.task {
            Some(ref task) => (
                task.enable_paired_orphan_gc,
                task.protect_subtitles_on_delete,
                task.clean_empty_folders,
            ),
            None => (true, true, false),
        };
        let candidate_exec = candidate.to_path_buf();
        let canonical_root = matched.canonical_root.clone();
        let delete_fs_guard = Arc::clone(&fs_guard);
        let (outcome, gc_err) = match self
            .run_emby_blocking(
                blocking_fs_semaphore,
                "delete_strm_permit",
                "delete_strm",
                "执行 Emby 删除本地 STRM 任务异常",
                move || {
                    // Retain the directory lock until remove_file and GC complete even if awaiting times out.
                    let _delete_fs_guard = delete_fs_guard;
                    remove_emby_strm_and_gc(
                        &candidate_exec,
                        &canonical_root,
                        enable_gc,
                        protect_subs,
                        clean_empty,
                    )
                },
            )
            .await?
        {
            BoundedWait::Ready(result) => result,
            BoundedWait::Outcome(early) => return Ok(early),
        };

        if let EmbyDeleteOutcome::IoError {
            operation,
            ref message,
        } = outcome
        {
            self.emit_log(
                "WARN",
                "DeleteGuard",
                format!(
                    "执行 Emby 删除本地 STRM 时发生文件系统 I/O 错误 ({}, {}): {}",
                    operation,
                    candidate.display(),
                    message
                ),
            );
        }

        if let EmbyDeleteOutcome::Deleted(ref canonical_strm) = outcome {
            if let Some(err_msg) = gc_err {
                self.emit_log(
                    "WARN",
                    "EmbyDeleteSync",
                    format!(
                        "清理已删除 STRM 关联元数据失败 ({}): {}",
                        canonical_strm.display(),
                        err_msg
                    ),
                );
            }
            if let Err(err) = self.record_task_deletes(&breaker_scope.task_id, 1).await {
                self.emit_log(
                    "WARN",
                    "DeleteGuard",
                    format!(
                        "记录任务 '{}' 的 Emby 删除计数失败: {}",
                        breaker_scope.task_name, err
                    ),
                );
                return Err(err);
            }
        }
        Ok(outcome)
    }
}
