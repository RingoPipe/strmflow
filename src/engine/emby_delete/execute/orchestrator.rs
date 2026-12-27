use super::super::target::resolve_emby_delete_target;
use super::super::types::{
    BoundedWait, EmbyBreakerScope, EmbyDeleteOutcome, EmbyTargetResolution, MatchedEmbyTarget,
};
use super::fs_remove::remove_emby_strm_and_gc;
use crate::engine::SyncCoordinator;
use crate::models::AppConfig;
use anyhow::Result;
use std::path::Path;
use std::sync::Arc;

impl SyncCoordinator {
    async fn resolve_emby_delete_target_guarded(
        &self,
        cfg: &AppConfig,
        candidate: &Path,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
    ) -> Result<std::result::Result<Box<MatchedEmbyTarget>, EmbyDeleteOutcome>> {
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
            BoundedWait::Outcome(early) => return Ok(Err(early)),
        };

        match resolution {
            EmbyTargetResolution::Matched(matched) => Ok(Ok(matched)),
            EmbyTargetResolution::NotFound => Ok(Err(EmbyDeleteOutcome::NotFound)),
            EmbyTargetResolution::Rejected => Ok(Err(EmbyDeleteOutcome::Rejected)),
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
                Ok(Err(EmbyDeleteOutcome::IoError { operation, message }))
            }
        }
    }

    async fn finalize_emby_delete_outcome(
        &self,
        candidate: &Path,
        breaker_scope: &EmbyBreakerScope,
        outcome: EmbyDeleteOutcome,
        gc_err: Option<String>,
    ) -> Result<EmbyDeleteOutcome> {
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
        let matched = match self
            .resolve_emby_delete_target_guarded(cfg, candidate, blocking_fs_semaphore)
            .await?
        {
            Ok(matched) => matched,
            Err(early) => return Ok(early),
        };

        let mut lock_dirs = vec![matched.raw_root.clone()];
        if !crate::path_utils::path_eq(&matched.raw_root, &matched.canonical_root) {
            lock_dirs.push(matched.canonical_root.clone());
        }
        let fs_guard = match self.lock_emby_strm_dirs_bounded(&lock_dirs).await? {
            BoundedWait::Ready(guard) => Arc::new(guard),
            BoundedWait::Outcome(early) => return Ok(early),
        };
        if self.is_shutting_down() {
            return Ok(EmbyDeleteOutcome::ShuttingDown);
        }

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
        if self.is_shutting_down() {
            return Ok(EmbyDeleteOutcome::ShuttingDown);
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

        self.finalize_emby_delete_outcome(candidate, &breaker_scope, outcome, gc_err)
            .await
    }
}
