use super::{CircuitBreakerScanRequirement, SyncCoordinator};
use crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX;
use crate::metadata::{
    count_surviving_main_strms, count_surviving_main_strms_up_to, gc_after_strm_deleted,
};
use crate::models::{
    AppConfig, ApprovalBatchKind, PendingApprovalBatch, SyncTask, DEFAULT_MAX_DELETE_COUNT,
    DEFAULT_MAX_DELETE_RATIO,
};
use anyhow::{anyhow, Result};
use chrono::Utc;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use uuid::Uuid;

pub(super) const EMBY_DEFAULT_ROOT_TASK_ID: &str = "__emby_default_strm_root__";
const EMBY_DEFAULT_ROOT_TASK_NAME: &str = "默认 STRM 根目录";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmbyDeleteOutcome {
    Deleted(PathBuf),
    CircuitBreakerTriggered {
        path: PathBuf,
        batch_id: String,
    },
    NotFound,
    Rejected,
    SemaphoreClosed,
    TimedOut {
        stage: &'static str,
    },
    ShuttingDown,
    IoError {
        operation: &'static str,
        message: String,
    },
}

struct MatchedEmbyTarget {
    raw_root: PathBuf,
    canonical_root: PathBuf,
    canonical_strm: PathBuf,
    task: Option<SyncTask>,
}

enum EmbyTargetResolution {
    Matched(Box<MatchedEmbyTarget>),
    NotFound,
    Rejected,
    IoError {
        operation: &'static str,
        message: String,
    },
}

pub(super) enum BoundedWait<T> {
    Ready(T),
    Outcome(EmbyDeleteOutcome),
}

fn resolve_emby_delete_target(
    candidate: &Path,
    cfg: &AppConfig,
    tasks: &[SyncTask],
) -> EmbyTargetResolution {
    let meta = match std::fs::symlink_metadata(candidate) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return EmbyTargetResolution::NotFound;
        }
        Err(e) => {
            return EmbyTargetResolution::IoError {
                operation: "symlink_metadata",
                message: e.to_string(),
            };
        }
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return EmbyTargetResolution::Rejected;
    }
    let canonical_target = match crate::path_utils::canonicalize_clean(candidate) {
        Ok(path) => path,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return EmbyTargetResolution::NotFound;
        }
        Err(e) => {
            return EmbyTargetResolution::IoError {
                operation: "canonicalize",
                message: e.to_string(),
            };
        }
    };
    if !canonical_target.is_file() {
        return EmbyTargetResolution::Rejected;
    }
    let is_strm = canonical_target
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.eq_ignore_ascii_case("strm"))
        .unwrap_or(false);
    if !is_strm {
        return EmbyTargetResolution::Rejected;
    }

    let mut root_candidates: Vec<(PathBuf, PathBuf, Option<SyncTask>)> = Vec::new();
    for task in tasks {
        for raw_root in SyncCoordinator::collect_task_strm_roots(task) {
            if raw_root.as_os_str().is_empty() {
                continue;
            }
            if let Ok(canon) = crate::path_utils::canonicalize_clean(&raw_root) {
                if canon.is_dir() {
                    root_candidates.push((raw_root, canon, Some(task.clone())));
                }
            }
        }
    }
    let default_root_str = cfg.strm_defaults.default_strm_output_root.trim();
    if !default_root_str.is_empty() {
        let raw_default = PathBuf::from(default_root_str);
        if let Ok(canon) = crate::path_utils::canonicalize_clean(&raw_default) {
            if canon.is_dir() {
                root_candidates.push((raw_default, canon, None));
            }
        }
    }

    let matched = root_candidates
        .into_iter()
        .filter(|(_, canon_root, _)| {
            crate::path_utils::path_strictly_within(&canonical_target, canon_root)
        })
        .max_by_key(|(_, canon_root, task_opt)| {
            (canon_root.components().count(), task_opt.is_some())
        });

    match matched {
        Some((raw_root, canonical_root, task)) => {
            EmbyTargetResolution::Matched(Box::new(MatchedEmbyTarget {
                raw_root,
                canonical_root,
                canonical_strm: canonical_target,
                task,
            }))
        }
        None => EmbyTargetResolution::Rejected,
    }
}

pub(super) struct EmbyBreakerScope {
    pub(super) task_id: String,
    pub(super) task_name: String,
    pub(super) circuit_breaker_enabled: bool,
    pub(super) max_delete_count: usize,
    pub(super) max_delete_ratio: f64,
    pub(super) strm_roots: Vec<PathBuf>,
}

impl EmbyBreakerScope {
    fn from_match(matched: &MatchedEmbyTarget, cfg: &AppConfig) -> Self {
        match matched.task {
            Some(ref task) => Self {
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                circuit_breaker_enabled: task.circuit_breaker_enabled,
                max_delete_count: task.max_delete_count,
                max_delete_ratio: task.max_delete_ratio,
                strm_roots: SyncCoordinator::collect_task_strm_roots(task),
            },
            None => Self {
                task_id: EMBY_DEFAULT_ROOT_TASK_ID.to_string(),
                task_name: EMBY_DEFAULT_ROOT_TASK_NAME.to_string(),
                circuit_breaker_enabled: cfg.strm_defaults.default_circuit_breaker_enabled,
                max_delete_count: DEFAULT_MAX_DELETE_COUNT,
                max_delete_ratio: DEFAULT_MAX_DELETE_RATIO,
                strm_roots: vec![matched.canonical_root.clone()],
            },
        }
    }
}

impl SyncCoordinator {
    async fn acquire_emby_fs_permit_until(
        &self,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
        deadline: tokio::time::Instant,
        stage: &'static str,
    ) -> BoundedWait<tokio::sync::OwnedSemaphorePermit> {
        if self.is_shutting_down() {
            return BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown);
        }
        let mut shutdown_rx = self.shutdown_rx();
        tokio::select! {
            biased;
            _ = super::wait_for_shutdown(&mut shutdown_rx) => {
                BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown)
            }
            res = tokio::time::timeout_at(deadline, Arc::clone(blocking_fs_semaphore).acquire_owned()) => {
                match res {
                    Ok(Ok(permit)) => BoundedWait::Ready(permit),
                    Ok(Err(_)) => BoundedWait::Outcome(EmbyDeleteOutcome::SemaphoreClosed),
                    Err(_) => BoundedWait::Outcome(EmbyDeleteOutcome::TimedOut { stage }),
                }
            }
        }
    }

    pub(super) async fn run_emby_blocking_with_timeout<T, F>(
        &self,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
        timeout: Duration,
        permit_stage: &'static str,
        exec_stage: &'static str,
        join_err_label: &'static str,
        f: F,
    ) -> Result<BoundedWait<T>>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let deadline = tokio::time::Instant::now() + timeout;
        let permit = match self
            .acquire_emby_fs_permit_until(blocking_fs_semaphore, deadline, permit_stage)
            .await
        {
            BoundedWait::Ready(permit) => permit,
            BoundedWait::Outcome(outcome) => return Ok(BoundedWait::Outcome(outcome)),
        };

        if self.is_shutting_down() {
            return Ok(BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown));
        }

        let mut shutdown_rx = self.shutdown_rx();
        // Move the semaphore permit into the blocking task so it stays held if awaiting times out.
        let handle = tokio::task::spawn_blocking(move || {
            let _fs_permit = permit;
            f()
        });

        tokio::select! {
            biased;
            _ = super::wait_for_shutdown(&mut shutdown_rx) => {
                Ok(BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown))
            }
            res = tokio::time::timeout_at(deadline, handle) => {
                match res {
                    Ok(Ok(value)) => Ok(BoundedWait::Ready(value)),
                    Ok(Err(join_err)) => Err(anyhow!("{}: {}", join_err_label, join_err)),
                    Err(_) => Ok(BoundedWait::Outcome(EmbyDeleteOutcome::TimedOut {
                        stage: exec_stage,
                    })),
                }
            }
        }
    }

    async fn run_emby_blocking<T, F>(
        &self,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
        permit_stage: &'static str,
        exec_stage: &'static str,
        join_err_label: &'static str,
        f: F,
    ) -> Result<BoundedWait<T>>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        self.run_emby_blocking_with_timeout(
            blocking_fs_semaphore,
            self.blocking_fs_interactive_timeout(),
            permit_stage,
            exec_stage,
            join_err_label,
            f,
        )
        .await
    }

    async fn lock_emby_strm_dirs_bounded(
        &self,
        lock_dirs: &[PathBuf],
    ) -> Result<BoundedWait<super::StrmDirLockGuard>> {
        if self.is_shutting_down() {
            return Ok(BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown));
        }
        let mut shutdown_rx = self.shutdown_rx();
        let timeout_dur = self.blocking_fs_interactive_timeout();
        tokio::select! {
            biased;
            _ = super::wait_for_shutdown(&mut shutdown_rx) => {
                Ok(BoundedWait::Outcome(EmbyDeleteOutcome::ShuttingDown))
            }
            res = tokio::time::timeout(
                timeout_dur,
                self.lock_for_strm_dirs_cancellable(lock_dirs, None),
            ) => match res {
                Ok(Ok(guard)) => Ok(BoundedWait::Ready(guard)),
                Ok(Err(err)) => Err(err),
                Err(_) => Ok(BoundedWait::Outcome(EmbyDeleteOutcome::TimedOut {
                    stage: "strm_dir_lock",
                })),
            }
        }
    }

    pub(super) async fn check_emby_circuit_breaker(
        &self,
        scope: &EmbyBreakerScope,
        canonical_strm: &Path,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
    ) -> Result<Option<EmbyDeleteOutcome>> {
        if !scope.circuit_breaker_enabled {
            return Ok(None);
        }
        let recent = match self.recent_task_delete_count(&scope.task_id).await {
            Ok(count) => count,
            Err(err) => {
                self.emit_log(
                    "WARN",
                    "DeleteGuard",
                    format!(
                        "读取任务 '{}' 近期删除计数失败，已中止 Emby 删除同步: {}",
                        scope.task_name, err
                    ),
                );
                return Err(err);
            }
        };
        let effective_deletes = recent.saturating_add(1);
        let scan_req = Self::circuit_breaker_scan_requirement(
            scope.circuit_breaker_enabled,
            scope.max_delete_count,
            scope.max_delete_ratio,
            effective_deletes,
            0,
        );
        let disk_existing_strms = match scan_req {
            CircuitBreakerScanRequirement::NotNeeded => 0,
            CircuitBreakerScanRequirement::Bounded(limit) if limit.saturating_sub(recent) == 0 => 0,
            scan_req => {
                let strm_roots = Self::dedupe_and_prune_strm_roots(scope.strm_roots.clone());
                match self
                    .run_emby_blocking_with_timeout(
                        blocking_fs_semaphore,
                        self.blocking_fs_bulk_timeout(),
                        "circuit_breaker_scan_permit",
                        "circuit_breaker_scan",
                        "统计存量 STRM 数量任务异常",
                        move || match scan_req {
                            CircuitBreakerScanRequirement::NotNeeded => 0,
                            CircuitBreakerScanRequirement::Bounded(limit) => {
                                let disk_limit = limit.saturating_sub(recent);
                                let mut total = 0usize;
                                for root in &strm_roots {
                                    let remaining = disk_limit.saturating_sub(total);
                                    if remaining == 0 {
                                        break;
                                    }
                                    total = total.saturating_add(count_surviving_main_strms_up_to(
                                        root,
                                        Some(remaining),
                                    ));
                                    if total >= disk_limit {
                                        break;
                                    }
                                }
                                total
                            }
                            CircuitBreakerScanRequirement::Unbounded => strm_roots
                                .iter()
                                .map(|r| count_surviving_main_strms(r))
                                .sum::<usize>(),
                        },
                    )
                    .await?
                {
                    BoundedWait::Ready(count) => count,
                    BoundedWait::Outcome(early) => return Ok(Some(early)),
                }
            }
        };
        let total_existing_strms = disk_existing_strms.saturating_add(recent);
        let Some(mut trigger) = Self::evaluate_circuit_breaker_with_window(
            scope.circuit_breaker_enabled,
            scope.max_delete_count,
            scope.max_delete_ratio,
            1,
            recent,
            super::INCREMENTAL_DELETE_WINDOW_MINS,
            total_existing_strms,
        ) else {
            return Ok(None);
        };
        trigger.meta.source = Some("emby_webhook".to_string());

        let batch = PendingApprovalBatch {
            id: Uuid::new_v4().to_string(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: scope.task_id.clone(),
            task_name: scope.task_name.clone(),
            created_at: Utc::now(),
            reason: format!("{}{}", EMBY_DELETE_APPROVAL_REASON_PREFIX, trigger.message),
            breaker_meta: Some(trigger.meta),
            delete_strm_paths: vec![canonical_strm.to_string_lossy().to_string()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        };
        let batch_id = self.db.save_or_merge_emby_pending_approval(&batch).await?;
        crate::metrics::record_circuit_breaker_trigger("emby_webhook", trigger.reason.as_str());
        self.emit_log("WARN", "DeleteGuard", &batch.reason);
        Ok(Some(EmbyDeleteOutcome::CircuitBreakerTriggered {
            path: canonical_strm.to_path_buf(),
            batch_id,
        }))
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
                    let meta = match std::fs::symlink_metadata(&candidate_exec) {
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
                    let canonical_strm =
                        match crate::path_utils::canonicalize_clean(&candidate_exec) {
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
                        || !crate::path_utils::path_strictly_within(
                            &canonical_strm,
                            &canonical_root,
                        )
                    {
                        return (EmbyDeleteOutcome::Rejected, None);
                    }
                    match std::fs::remove_file(&canonical_strm) {
                        Ok(()) => {
                            let gc_err = if enable_gc {
                                gc_after_strm_deleted(
                                    &canonical_root,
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
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                            (EmbyDeleteOutcome::NotFound, None)
                        }
                        Err(e) => (
                            EmbyDeleteOutcome::IoError {
                                operation: "remove_file",
                                message: e.to_string(),
                            },
                            None,
                        ),
                    }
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
