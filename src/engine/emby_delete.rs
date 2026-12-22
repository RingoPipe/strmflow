use super::{CircuitBreakerScanRequirement, SyncCoordinator, INCREMENTAL_DELETE_WINDOW};
use crate::db::EMBY_DELETE_APPROVAL_REASON_PREFIX;
use crate::metadata::gc_after_strm_deleted;
use crate::models::{AppConfig, ApprovalBatchKind, PendingApprovalBatch, SyncTask};
use anyhow::{anyhow, Result};
use chrono::Utc;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmbyDeleteOutcome {
    Deleted(PathBuf),
    CircuitBreakerTriggered { path: PathBuf, batch_id: String },
    NotFound,
    Rejected,
    SemaphoreClosed,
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
        Err(_) => return EmbyTargetResolution::Rejected,
    };
    if meta.file_type().is_symlink() || !meta.is_file() {
        return EmbyTargetResolution::Rejected;
    }
    let Ok(canonical_target) = crate::path_utils::canonicalize_clean(candidate) else {
        return EmbyTargetResolution::Rejected;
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

impl SyncCoordinator {
    pub(super) fn recent_emby_delete_count_at(&self, task_id: &str, now: Instant) -> usize {
        let mut map = self.recent_emby_deletes.lock();
        let Some(entries) = map.get_mut(task_id) else {
            return 0;
        };
        while let Some(&(ts, _)) = entries.front() {
            if now.saturating_duration_since(ts) >= INCREMENTAL_DELETE_WINDOW {
                entries.pop_front();
            } else {
                break;
            }
        }
        if entries.is_empty() {
            map.remove(task_id);
            return 0;
        }
        entries
            .iter()
            .fold(0usize, |acc, &(_, count)| acc.saturating_add(count))
    }

    pub(super) fn record_emby_delete_at(&self, task_id: &str, count: usize, now: Instant) {
        if count == 0 {
            return;
        }
        let mut map = self.recent_emby_deletes.lock();
        let entries = map.entry(task_id.to_string()).or_default();
        while let Some(&(ts, _)) = entries.front() {
            if now.saturating_duration_since(ts) >= INCREMENTAL_DELETE_WINDOW {
                entries.pop_front();
            } else {
                break;
            }
        }
        entries.push_back((now, count));
    }

    async fn check_emby_circuit_breaker(
        &self,
        task: &SyncTask,
        canonical_strm: &Path,
        blocking_fs_semaphore: &Arc<tokio::sync::Semaphore>,
    ) -> Result<Option<EmbyDeleteOutcome>> {
        if !task.circuit_breaker_enabled {
            return Ok(None);
        }
        let recent = self.recent_emby_delete_count_at(&task.id, Instant::now());
        let effective_deletes = recent.saturating_add(1);
        let scan_req = Self::circuit_breaker_scan_requirement(
            task.circuit_breaker_enabled,
            task.max_delete_count,
            task.max_delete_ratio,
            effective_deletes,
            0,
        );
        let disk_existing_strms = if matches!(scan_req, CircuitBreakerScanRequirement::NotNeeded) {
            0
        } else {
            let Ok(_fs_permit) = Arc::clone(blocking_fs_semaphore).acquire_owned().await else {
                return Ok(Some(EmbyDeleteOutcome::SemaphoreClosed));
            };
            Self::count_existing_strms_for_breaker(
                scan_req,
                recent,
                Self::collect_task_strm_roots(task),
            )
            .await?
        };
        let total_existing_strms = disk_existing_strms.saturating_add(recent);
        let Some(trigger) = Self::evaluate_circuit_breaker_with_window(
            task.circuit_breaker_enabled,
            task.max_delete_count,
            task.max_delete_ratio,
            1,
            recent,
            super::INCREMENTAL_DELETE_WINDOW_MINS,
            total_existing_strms,
        ) else {
            return Ok(None);
        };

        let batch = PendingApprovalBatch {
            id: Uuid::new_v4().to_string(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: task.id.clone(),
            task_name: task.name.clone(),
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
        let tasks = self.db.list_tasks().await.unwrap_or_default();
        let cfg_bg = cfg.clone();
        let cand_bg = candidate.to_path_buf();
        let resolution = {
            let Ok(_fs_permit) = Arc::clone(blocking_fs_semaphore).acquire_owned().await else {
                return Ok(EmbyDeleteOutcome::SemaphoreClosed);
            };
            tokio::task::spawn_blocking(move || {
                resolve_emby_delete_target(&cand_bg, &cfg_bg, &tasks)
            })
            .await
            .map_err(|e| anyhow!("解析 Emby 删除路径任务异常: {}", e))?
        };

        let matched = match resolution {
            EmbyTargetResolution::Matched(m) => m,
            EmbyTargetResolution::NotFound => return Ok(EmbyDeleteOutcome::NotFound),
            EmbyTargetResolution::Rejected => return Ok(EmbyDeleteOutcome::Rejected),
        };

        let mut lock_dirs = vec![matched.raw_root.clone()];
        if !crate::path_utils::path_eq(&matched.raw_root, &matched.canonical_root) {
            lock_dirs.push(matched.canonical_root.clone());
        }
        let _fs_guard = self
            .lock_for_strm_dirs_cancellable(&lock_dirs, None)
            .await?;

        if let Some(ref task) = matched.task {
            if let Some(early_outcome) = self
                .check_emby_circuit_breaker(task, &matched.canonical_strm, blocking_fs_semaphore)
                .await?
            {
                return Ok(early_outcome);
            }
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
        let outcome = {
            let Ok(_fs_permit) = Arc::clone(blocking_fs_semaphore).acquire_owned().await else {
                return Ok(EmbyDeleteOutcome::SemaphoreClosed);
            };
            tokio::task::spawn_blocking(move || {
                let meta = match std::fs::symlink_metadata(&candidate_exec) {
                    Ok(m) => m,
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                        return EmbyDeleteOutcome::NotFound;
                    }
                    Err(_) => return EmbyDeleteOutcome::Rejected,
                };
                if meta.file_type().is_symlink() || !meta.is_file() {
                    return EmbyDeleteOutcome::Rejected;
                }
                let Ok(canonical_strm) = crate::path_utils::canonicalize_clean(&candidate_exec)
                else {
                    return EmbyDeleteOutcome::Rejected;
                };
                if !canonical_strm.is_file()
                    || !crate::path_utils::path_strictly_within(&canonical_strm, &canonical_root)
                {
                    return EmbyDeleteOutcome::Rejected;
                }
                if std::fs::remove_file(&canonical_strm).is_ok() {
                    if enable_gc {
                        let _ = gc_after_strm_deleted(
                            &canonical_root,
                            &canonical_strm,
                            protect_subs,
                            clean_empty,
                            false,
                        );
                    }
                    EmbyDeleteOutcome::Deleted(canonical_strm)
                } else {
                    EmbyDeleteOutcome::NotFound
                }
            })
            .await
            .map_err(|e| anyhow!("执行 Emby 删除本地 STRM 任务异常: {}", e))?
        };

        if matches!(outcome, EmbyDeleteOutcome::Deleted(_)) {
            if let Some(ref task) = matched.task {
                self.record_emby_delete_at(&task.id, 1, Instant::now());
            }
        }
        Ok(outcome)
    }
}
