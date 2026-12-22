use super::helpers::{
    count_retryable_apply_errors, is_pure_attribute_touch, should_use_sync_rclone_barrier,
};
use super::locks::{
    lock_mutex_cancellable, lock_mutex_owned_cancellable, sleep_cancellable, StrmDirLockGuard,
};
use super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange, StagedTreeOverlay};
use super::pool::ResolvedReadPool;
use super::task_apply::{DeferredApprovalTelemetry, TaskDeferredTransferCtx, TaskLocalApplyOutput};
use super::{SyncCoordinator, MAX_CONSECUTIVE_TOKEN_DEFERRALS};
use crate::db::BlockingReadDb;
use crate::gdrive::DriveChangeEntry;
use crate::integrations::{optimize_downstream_events, RcloneRefreshHint};
use crate::job_control::JobControl;
use crate::models::*;
use crate::path_utils::AncestorPrefixSet;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

fn is_cancelled_error(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("任务已取消") || msg.contains("已手动停止")
}

/// Result of post-mutation reconciliation for a drive after File Manager cloud writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReconcileOutcome {
    /// Cloud mutations were committed to SQLite (via Changes API catchup or bulk tree rebuild).
    Committed,
    /// Drive is tokenized and incremental sync deferred advancing `start_page_token` (e.g.
    /// retryable apply errors). `gd_nodes` remains aligned at `base_token` and Rclone refresh
    /// was already dispatched on attempt 1; callers must not mutate `gd_nodes` or re-send Rclone hints.
    Deferred,
    /// Drive is tokenized and incremental sync did not commit (e.g. `changes.list` eventual
    /// consistency lag, mount health abort, or CAS retry exhaustion). Single-writer sync
    /// ownership is preserved: callers must not mutate `gd_nodes` so the next incremental sync
    /// atomically reconciles `gd_nodes`, `.strm`, metadata, and Emby.
    FallbackRequired,
    /// Drive has no `start_page_token` (or does not exist), so the caller must run its locked
    /// SQLite `gd_nodes` fallback and Rclone refresh hints directly.
    Untokenized,
}

impl ReconcileOutcome {
    /// Returns `true` only when the drive is untokenized and the caller should execute its
    /// locked SQLite `gd_nodes` fallback directly.
    pub fn should_write_sqlite_fallback(self) -> bool {
        matches!(self, Self::Untokenized)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IncrementalSyncStatus {
    Committed,
    EmptyChanges,
    MountHealthAborted,
    CasExhausted,
    Deferred,
}

struct IncrementalSyncOutcome {
    reports: Vec<SyncExecutionStats>,
    status: IncrementalSyncStatus,
}

#[derive(Debug, Clone)]
pub(super) struct PendingBroadcast {
    pub(super) event_kind: String,
    pub(super) title: String,
    pub(super) body: String,
}

#[derive(Debug, Clone)]
pub(super) struct PendingTaskDownstream {
    pub(super) cfg: AppConfig,
    pub(super) task_name: String,
    pub(super) drive_id: String,
    pub(super) protected_roots: Vec<String>,
    pub(super) downstream_events: Vec<DownstreamChangeEvent>,
    pub(super) broadcast_event: String,
    pub(super) broadcast_title: String,
    pub(super) stats: SyncExecutionStats,
    pub(super) extra_broadcasts: Vec<PendingBroadcast>,
}

pub(super) struct StagedChange {
    pub(super) entry: DriveChangeEntry,
    pub(super) is_dir: bool,
    pub(super) old_path: Option<String>,
    pub(super) old_parent_id: String,
    pub(super) old_name: String,
    pub(super) old_md5: String,
    pub(super) old_size: i64,
}

struct Pass1StagedBatch {
    coalesced_len: usize,
    staged_alive: Vec<StagedChange>,
    staged_deleted: Vec<StagedChange>,
}

struct Pass3ResolvedBatch {
    resolved_changes: Vec<ResolvedCloudChange>,
    orphan_alive_count: usize,
}

struct StagedIncrementalWindow {
    drive: DriveRecord,
    acc: GoogleAccount,
    base_token: String,
    new_token: String,
    overlay: StagedTreeOverlay,
    resolved_changes: Vec<ResolvedCloudChange>,
    defer_token_advance: bool,
    rclone_hints: Vec<RcloneRefreshHint>,
    alist_refresh_paths: Vec<(String, bool)>,
    deferred_rclone_alist: bool,
}

enum IncrementalWindowOutcome {
    Retry,
    Done(Vec<SyncExecutionStats>),
    Overflow {
        drive_name: String,
        err: anyhow::Error,
    },
    Ready(Box<StagedIncrementalWindow>),
}

struct PlannedIncrementalTask {
    task: SyncTask,
    task_roots: Vec<PathBuf>,
    local_out: TaskLocalApplyOutput,
}

struct PreCommitTaskPlanAggregate {
    planned_tasks: Vec<PlannedIncrementalTask>,
    pending_approval_batches: Vec<PendingApprovalBatch>,
    uploaded_meta_nodes: Vec<CloudNode>,
}

struct TaskApplyAggregate {
    all_reports: Vec<SyncExecutionStats>,
    pending_downstream: Vec<PendingTaskDownstream>,
    task_updates: Vec<(SyncTask, SyncExecutionStats)>,
    delete_events: Vec<crate::db::IncrementalDeleteEvent>,
    approval_telemetry: Vec<DeferredApprovalTelemetry>,
}

struct IncrementalRunCtx<'a> {
    drive_id: &'a str,
    tasks: &'a [SyncTask],
    cfg: &'a AppConfig,
    trigger_source: &'a str,
    dry_run: bool,
    inc_job_id: Option<&'a str>,
    effective_ctrl: Option<&'a Arc<JobControl>>,
}

impl<'a> IncrementalRunCtx<'a> {
    fn ctrl_ref(&self) -> Option<&JobControl> {
        self.effective_ctrl.map(|c| c.as_ref())
    }
}

struct IncrementalTaskTarget {
    task: SyncTask,
    fs_guard: Option<StrmDirLockGuard>,
    task_roots: Vec<PathBuf>,
}

fn has_monitor_prefix_strictly_inside(ancestor_path: &str, monitor_prefixes: &[String]) -> bool {
    let anc = ancestor_path.trim_end_matches('/');
    monitor_prefixes.iter().any(|prefix| {
        let p = prefix.trim_end_matches('/');
        if anc.is_empty() {
            !p.is_empty()
        } else {
            p.len() > anc.len() && p.starts_with(anc) && p.as_bytes()[anc.len()] == b'/'
        }
    })
}

fn has_prunable_ancestor_id(
    db: &BlockingReadDb,
    drive_id: &str,
    overlay: &StagedTreeOverlay,
    file_id: &str,
    prunable_ancestor_ids: &HashSet<&str>,
    parent_cache: &mut HashMap<String, Option<String>>,
) -> bool {
    if prunable_ancestor_ids.is_empty() {
        return false;
    }
    let mut cur = file_id.to_string();
    let mut visited: HashSet<String> = HashSet::new();
    visited.insert(cur.clone());
    loop {
        let parent = if let Some(cached) = parent_cache.get(&cur) {
            cached.clone()
        } else {
            let resolved = match overlay.get_effective_node(db, &cur) {
                Ok(Some(node)) if !node.parent_id.is_empty() && node.id != drive_id => {
                    Some(node.parent_id)
                }
                _ => None,
            };
            parent_cache.insert(cur.clone(), resolved.clone());
            resolved
        };
        let Some(pid) = parent else {
            return false;
        };
        if prunable_ancestor_ids.contains(pid.as_str()) {
            return true;
        }
        if pid == drive_id || !visited.insert(pid.clone()) {
            return false;
        }
        cur = pid;
    }
}

impl SyncCoordinator {
    pub(super) fn collect_enabled_task_monitor_prefixes(
        drive_name: &str,
        tasks: &[SyncTask],
    ) -> Vec<String> {
        let mut prefixes = Vec::new();
        let mut seen = HashSet::new();
        for task in tasks {
            if !task.enabled {
                continue;
            }
            for mapping in task.effective_mappings() {
                let prefix = Self::normalize_monitor_prefix(drive_name, &mapping.cloud_path);
                if seen.insert(prefix.clone()) {
                    prefixes.push(prefix);
                }
            }
        }
        prefixes
    }

    #[cfg(test)]
    pub(super) fn build_incremental_apply_snapshot(
        db: &BlockingReadDb,
        drive_id: &str,
        changes: &[ResolvedCloudChange],
        overlay: &StagedTreeOverlay,
    ) -> IncrementalApplySnapshot {
        let mut overlay_copy = overlay.clone();
        Self::build_incremental_apply_snapshot_with_prefixes(
            db,
            drive_id,
            changes,
            &mut overlay_copy,
            None,
        )
    }

    pub(super) fn build_incremental_apply_snapshot_with_prefixes(
        db: &BlockingReadDb,
        drive_id: &str,
        changes: &[ResolvedCloudChange],
        overlay: &mut StagedTreeOverlay,
        monitor_prefixes: Option<&[String]>,
    ) -> IncrementalApplySnapshot {
        let mut snapshot = IncrementalApplySnapshot::default();
        let mut eligible_dirs: Vec<(&str, &str)> = Vec::new();
        let mut sibling_queries: Vec<(String, String, String)> = Vec::new();

        for ch in changes {
            if ch.is_dir && ch.old_path != ch.new_path {
                if let Some(ref np) = ch.new_path {
                    eligible_dirs.push((ch.file_id.as_str(), np.as_str()));
                }
            }
            if !ch.old_parent_id.is_empty()
                && !ch.old_name.is_empty()
                && (ch.new_path.is_none() || ch.old_path != ch.new_path)
            {
                sibling_queries.push((
                    ch.old_parent_id.clone(),
                    ch.old_name.clone(),
                    ch.file_id.clone(),
                ));
            }
        }

        if !eligible_dirs.is_empty() {
            let mut dir_root_ids: Vec<String> = Vec::with_capacity(eligible_dirs.len());
            let mut seen_dir_ids: HashSet<&str> = HashSet::with_capacity(eligible_dirs.len());
            if let Some(prefixes) = monitor_prefixes {
                eligible_dirs.sort_by_key(|(_, path)| path.len());
                let mut prunable_ancestor_ids: HashSet<&str> =
                    HashSet::with_capacity(eligible_dirs.len());
                let mut parent_cache: HashMap<String, Option<String>> = HashMap::new();
                for (file_id, new_path) in eligible_dirs {
                    if has_prunable_ancestor_id(
                        db,
                        drive_id,
                        overlay,
                        file_id,
                        &prunable_ancestor_ids,
                        &mut parent_cache,
                    ) {
                        continue;
                    }
                    if seen_dir_ids.insert(file_id) {
                        dir_root_ids.push(file_id.to_string());
                    }
                    if !has_monitor_prefix_strictly_inside(new_path, prefixes) {
                        prunable_ancestor_ids.insert(file_id);
                    }
                }
            } else {
                for (file_id, _) in eligible_dirs {
                    if seen_dir_ids.insert(file_id) {
                        dir_root_ids.push(file_id.to_string());
                    }
                }
            }

            if let Ok(subtrees) =
                overlay.list_subtrees_files_with_rel_path_batch(db, drive_id, &dir_root_ids)
            {
                snapshot.dir_subtrees = subtrees;
            }
        }

        if !sibling_queries.is_empty() {
            if let Ok(siblings) =
                overlay.find_surviving_siblings_batch(db, drive_id, &sibling_queries)
            {
                snapshot.surviving_siblings = siblings;
            }
        }

        snapshot
    }

    /// Dispatches collected downstream Emby, webhook, and broadcast notifications.
    /// Caller MUST NOT hold `drive_locks`.
    pub(super) async fn dispatch_pending_downstream(&self, items: Vec<PendingTaskDownstream>) {
        for item in items {
            for alert in item.extra_broadcasts {
                let _ = self
                    .dispatcher
                    .broadcast_notification(
                        &item.cfg,
                        &self.gdrive.get_client(),
                        &alert.event_kind,
                        &alert.title,
                        &alert.body,
                    )
                    .await;
            }
            if !item.downstream_events.is_empty() {
                let has_enabled_emby = item.cfg.emby_servers.iter().any(|s| {
                    s.enabled && !s.host.trim().is_empty() && !s.api_key.trim().is_empty()
                });
                let has_enabled_webhook = item
                    .cfg
                    .outbound_webhooks
                    .iter()
                    .any(|h| h.enabled && !h.url.trim().is_empty());
                let optimized = if has_enabled_emby || has_enabled_webhook {
                    optimize_downstream_events(&item.downstream_events, &item.protected_roots)
                } else {
                    Vec::new()
                };
                let proxy_client = self.gdrive.get_client();
                let (emby_logs, webhook_report, _notify_logs) = tokio::join!(
                    async {
                        if has_enabled_emby {
                            self.dispatcher
                                .notify_emby_changes_preoptimized(
                                    &item.cfg.emby_servers,
                                    &optimized,
                                    &item.downstream_events,
                                    &item.protected_roots,
                                )
                                .await
                        } else {
                            Vec::new()
                        }
                    },
                    async {
                        if has_enabled_webhook {
                            self.dispatcher
                                .notify_outbound_webhooks_preoptimized_report(
                                    &item.cfg.outbound_webhooks,
                                    &item.task_name,
                                    &item.drive_id,
                                    &optimized,
                                )
                                .await
                        } else {
                            crate::integrations::DispatchReport::default()
                        }
                    },
                    self.dispatcher.broadcast_sync_notification(
                        &item.cfg,
                        &proxy_client,
                        &item.broadcast_event,
                        &item.broadcast_title,
                        &item.stats,
                        &item.downstream_events,
                    ),
                );
                for m in emby_logs {
                    self.emit_log("INFO", "Emby", m);
                }
                for (is_failure, m) in webhook_report.into_classified_logs() {
                    let level = if is_failure { "WARN" } else { "INFO" };
                    self.emit_log(level, "Webhook", m);
                }
            }
        }
    }

    pub async fn run_drive_incremental_sync(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
    ) -> Result<Vec<SyncExecutionStats>> {
        self.run_drive_incremental_sync_with_control(drive_id, trigger_source, dry_run, None)
            .await
    }

    /// Reconciles a drive's SQLite `gd_nodes`, `start_page_token`, and local STRM libraries after
    /// File Manager cloud mutations complete.
    ///
    /// Returns `Ok(ReconcileOutcome::Untokenized)` when the drive is missing or has an empty
    /// `start_page_token` (the only case where callers may write `gd_nodes` directly),
    /// `Ok(ReconcileOutcome::Deferred)` when incremental sync deferred advancing `start_page_token`,
    /// and `Ok(ReconcileOutcome::FallbackRequired)` when incremental sync did not commit changes
    /// (empty Changes API lag while `mutated_count > 0`, mount health abort, or CAS exhaustion).
    /// On tokenized drives, callers must leave `gd_nodes` untouched so the next incremental sync
    /// reconciles `gd_nodes`, `.strm`, metadata, and Emby atomically. Runs a two-phase full-tree
    /// refresh plus per-task reconciliation for bulk Shared Drive mutations (>= 500 ops), or a
    /// locked incremental catchup otherwise, returning `Ok(ReconcileOutcome::Committed)` when
    /// committed.
    ///
    /// Caller MUST NOT hold `drive_locks`, `drive_incremental_locks`, `drive_maintenance_locks`,
    /// or `strm_dir_locks`.
    pub async fn reconcile_drive_after_cloud_mutation(
        &self,
        drive_id: &str,
        trigger_source: &str,
        mutated_count: usize,
    ) -> Result<ReconcileOutcome> {
        const BULK_CLOUD_MUTATION_TREE_REFRESH_THRESHOLD: usize = 500;

        let drive_id = drive_id.trim();
        if drive_id.is_empty() {
            return Ok(ReconcileOutcome::Untokenized);
        }
        let Some(drive) = self.db.get_drive(drive_id).await? else {
            return Ok(ReconcileOutcome::Untokenized);
        };
        if drive.start_page_token.trim().is_empty() {
            return Ok(ReconcileOutcome::Untokenized);
        }
        if mutated_count == 0 {
            return Ok(ReconcileOutcome::Committed);
        }

        if mutated_count >= BULK_CLOUD_MUTATION_TREE_REFRESH_THRESHOLD && drive.is_team_drive {
            return self
                .reconcile_bulk_shared_drive_mutation(&drive, trigger_source, mutated_count)
                .await;
        }

        let outcome = self
            .run_drive_incremental_sync_with_outcome(drive_id, trigger_source, false, None, None)
            .await?;
        match outcome.status {
            IncrementalSyncStatus::Committed => Ok(ReconcileOutcome::Committed),
            IncrementalSyncStatus::Deferred => Ok(ReconcileOutcome::Deferred),
            IncrementalSyncStatus::EmptyChanges
            | IncrementalSyncStatus::MountHealthAborted
            | IncrementalSyncStatus::CasExhausted => Ok(ReconcileOutcome::FallbackRequired),
        }
    }

    async fn reconcile_bulk_shared_drive_mutation(
        &self,
        drive: &DriveRecord,
        trigger_source: &str,
        mutated_count: usize,
    ) -> Result<ReconcileOutcome> {
        self.emit_log(
            "INFO",
            trigger_source,
            format!(
                "网盘 '{}' 本次文件管理操作产生 {} 项云端变更，自动并发刷新目录树并对账本地任务后再推进游标...",
                drive.drive_name, mutated_count
            ),
        );
        let outcome = self
            .pull_drive_full_tree_two_phase_with_control(
                &drive.drive_id,
                None,
                false,
                true,
                false,
                None,
            )
            .await?
            .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
        let cfg = self.db.load_config()?;
        let tasks: Vec<SyncTask> = self
            .db
            .list_tasks()
            .await?
            .into_iter()
            .filter(|t| t.enabled && t.drive_id == drive.drive_id)
            .collect();
        let (reconcile_all_ok, reports, pending_downstream) = self
            .reconcile_tasks_after_tree_rebuild(&drive.drive_id, outcome, tasks.clone(), &cfg, None)
            .await?;
        if !pending_downstream.is_empty() {
            self.dispatch_pending_downstream(pending_downstream).await;
        }
        if !reconcile_all_ok {
            let mut failed_details: Vec<String> = Vec::new();
            let reported_ids: HashSet<&str> = reports.iter().map(|r| r.task_id.as_str()).collect();
            for task in &tasks {
                if !reported_ids.contains(task.id.as_str()) {
                    failed_details.push(format!("任务 '{}' 对账失败", task.name));
                }
            }
            for rep in &reports {
                if !rep.errors.is_empty() {
                    failed_details.push(format!(
                        "任务 '{}' 存在 {} 项错误: {}",
                        rep.task_name,
                        rep.errors.len(),
                        rep.errors.join("; ")
                    ));
                }
            }
            if failed_details.is_empty() {
                bail!(
                    "网盘 '{}' 批量目录树重建后部分任务对账失败",
                    drive.drive_name
                );
            }
            bail!(
                "网盘 '{}' 批量目录树重建后 {} 个任务对账失败: {}",
                drive.drive_name,
                failed_details.len(),
                failed_details.join(" | ")
            );
        }
        Ok(ReconcileOutcome::Committed)
    }

    pub async fn run_drive_incremental_sync_with_control(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Vec<SyncExecutionStats>> {
        self.run_drive_incremental_sync_with_job(
            drive_id,
            trigger_source,
            dry_run,
            None,
            parent_ctrl,
        )
        .await
    }

    /// Runs incremental sync for a drive while holding `drive_locks` ONLY for SQLite/STRM
    /// state mutations and cursor advancement (never across full-tree pulls, Rclone/Alist waits,
    /// or downstream Emby/webhook/broadcast dispatch).
    /// Caller MUST NOT hold `self.lock_for_drive(drive_id)`.
    pub(super) async fn run_drive_incremental_sync_with_job(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
        existing_job_id: Option<&str>,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Vec<SyncExecutionStats>> {
        self.run_drive_incremental_sync_with_outcome(
            drive_id,
            trigger_source,
            dry_run,
            existing_job_id,
            parent_ctrl,
        )
        .await
        .map(|o| o.reports)
    }

    async fn run_drive_incremental_sync_with_outcome(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
        existing_job_id: Option<&str>,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<IncrementalSyncOutcome> {
        let t0 = Instant::now();
        let result = self
            .run_drive_incremental_sync_with_job_inner(
                drive_id,
                trigger_source,
                dry_run,
                existing_job_id,
                parent_ctrl,
            )
            .await;

        if !dry_run {
            let outcome = match &result {
                Ok(sync_out) => {
                    if sync_out.reports.iter().any(|r| !r.errors.is_empty()) {
                        "error"
                    } else {
                        "success"
                    }
                }
                Err(err) => {
                    if parent_ctrl.is_some_and(|c| c.is_cancelled()) || is_cancelled_error(err) {
                        "cancelled"
                    } else {
                        "error"
                    }
                }
            };
            crate::metrics::record_sync_run("incremental", outcome, t0.elapsed().as_secs_f64());
        }

        result
    }

    async fn run_drive_incremental_sync_with_job_inner(
        &self,
        drive_id: &str,
        trigger_source: &str,
        dry_run: bool,
        existing_job_id: Option<&str>,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<IncrementalSyncOutcome> {
        if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }
        let (initial_drive, tasks, cfg) = self.load_initial_incremental_context(drive_id).await?;
        if !dry_run {
            if let Some(mount_errs) = self
                .check_incremental_mount_health(&initial_drive, &tasks, &cfg, trigger_source)
                .await
            {
                return Ok(IncrementalSyncOutcome {
                    reports: mount_errs,
                    status: IncrementalSyncStatus::MountHealthAborted,
                });
            }
        }
        let (_inc_job, inc_job_id, effective_ctrl) = self.setup_incremental_job(
            &initial_drive,
            trigger_source,
            dry_run,
            existing_job_id,
            parent_ctrl,
        );
        let effective_ctrl_ref = effective_ctrl.as_deref();

        // Dry runs never mutate local files or SQLite state and must not acquire exclusive locks.
        let mut inc_guard = if !dry_run {
            let inc_lock = self.incremental_lock_for_drive(drive_id);
            Some(lock_mutex_owned_cancellable(inc_lock, effective_ctrl_ref).await?)
        } else {
            None
        };
        let lock = self.lock_for_drive(drive_id);

        let run_ctx = IncrementalRunCtx {
            drive_id,
            tasks: &tasks,
            cfg: &cfg,
            trigger_source,
            dry_run,
            inc_job_id: inc_job_id.as_deref(),
            effective_ctrl: effective_ctrl.as_ref(),
        };

        const MAX_CAS_ATTEMPTS: usize = 3;
        for _attempt in 0..MAX_CAS_ATTEMPTS {
            let mut window = match self
                .fetch_and_stage_incremental_window(&run_ctx, &lock)
                .await?
            {
                IncrementalWindowOutcome::Retry => continue,
                IncrementalWindowOutcome::Done(reports) => {
                    return Ok(IncrementalSyncOutcome {
                        reports,
                        status: IncrementalSyncStatus::EmptyChanges,
                    });
                }
                IncrementalWindowOutcome::Overflow { drive_name, err } => {
                    // Release `drive_incremental_locks` BEFORE two-phase lockless full-tree pull.
                    drop(inc_guard.take());
                    let reports = self
                        .handle_incremental_backlog_overflow(&run_ctx, &drive_name, &err)
                        .await?;
                    return Ok(IncrementalSyncOutcome {
                        reports,
                        status: IncrementalSyncStatus::Committed,
                    });
                }
                IncrementalWindowOutcome::Ready(w) => *w,
            };

            let monitor_prefixes =
                Self::collect_enabled_task_monitor_prefixes(&window.drive.drive_name, &tasks);

            // Strict lock ordering: acquire `drive_locks` briefly for snapshot without holding `strm_dir_locks`.
            let Some(apply_snapshot) = ({
                let _drive_guard = lock_mutex_cancellable(&lock, effective_ctrl_ref).await?;
                self.build_cas_apply_snapshot(
                    drive_id,
                    &window.base_token,
                    &mut window.resolved_changes,
                    &mut window.overlay,
                    monitor_prefixes,
                )
                .await?
            }) else {
                continue;
            };

            // Pre-commit planning, circuit-breaker evaluation, and deferred metadata transfers.
            let pre_commit = self
                .plan_incremental_tasks_before_commit(&run_ctx, &window, &apply_snapshot)
                .await?;

            let pre_commit_retryable_errors: usize = pre_commit
                .planned_tasks
                .iter()
                .map(|pt| count_retryable_apply_errors(&pt.local_out.stats))
                .sum();
            if pre_commit_retryable_errors > 0 {
                window.defer_token_advance = true;
            }

            let prev_deferrals = if !dry_run {
                self.consecutive_token_deferral_count(drive_id, &window.base_token)
            } else {
                0
            };
            let mut force_advance_on_cap = !dry_run
                && window.defer_token_advance
                && prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS;
            if force_advance_on_cap {
                window.defer_token_advance = false;
            }

            // Verify `cur_token == window.base_token` under `drive_locks` (without holding
            // `strm_dir_locks`) before executing any destructive local deletes.
            if !dry_run {
                let token_still_matches = {
                    let _drive_guard = lock_mutex_cancellable(&lock, effective_ctrl_ref).await?;
                    let cur_token = self
                        .db
                        .get_drive(drive_id)
                        .await?
                        .map(|d| d.start_page_token)
                        .unwrap_or_default();
                    cur_token == window.base_token
                };
                if !token_still_matches {
                    continue;
                }
            }

            #[cfg(test)]
            if let Some(notify) = self.test_post_token_check_notify.lock().clone() {
                notify.notify_one();
            }

            let skip_local_deletes = !dry_run && window.defer_token_advance;
            let mut agg = self
                .apply_committed_incremental_tasks(
                    &run_ctx,
                    &window,
                    pre_commit.planned_tasks,
                    skip_local_deletes,
                )
                .await?;

            let post_apply_retryable_errors: usize = agg
                .all_reports
                .iter()
                .map(count_retryable_apply_errors)
                .sum();
            let new_post_apply_retryable_errors =
                post_apply_retryable_errors.saturating_sub(pre_commit_retryable_errors);
            if !dry_run && new_post_apply_retryable_errors > 0 && !force_advance_on_cap {
                if prev_deferrals >= MAX_CONSECUTIVE_TOKEN_DEFERRALS {
                    force_advance_on_cap = true;
                    window.defer_token_advance = false;
                } else {
                    window.defer_token_advance = true;
                }
            }
            let retryable_apply_errors = post_apply_retryable_errors;
            let suppress_deferred_retry_side_effects =
                !dry_run && window.defer_token_advance && prev_deferrals >= 1;

            if !dry_run && window.defer_token_advance {
                // Pending approval batches are discarded when deferring cursor advance; strip
                // unpersisted approval IDs and alert broadcasts so history and notifications stay
                // consistent with SQLite `pending_approvals`.
                for rep in &mut agg.all_reports {
                    rep.pending_approval_id = None;
                }
                for (_, rep) in &mut agg.task_updates {
                    rep.pending_approval_id = None;
                }
                for pd in &mut agg.pending_downstream {
                    pd.extra_broadcasts.clear();
                    pd.stats.pending_approval_id = None;
                }
                agg.pending_downstream
                    .retain(|pd| !pd.downstream_events.is_empty());
            }

            if !dry_run {
                // Local filesystem apply has already run; acquire `drive_locks` non-cancellably
                // so cancellation does not leave disk mutations uncommitted.
                let committed = {
                    let _drive_guard = lock.lock().await;
                    self.commit_incremental_batch_cas(
                        drive_id,
                        &mut window,
                        pre_commit.uploaded_meta_nodes,
                        pre_commit.pending_approval_batches,
                        agg.delete_events,
                    )
                    .await?
                };
                if !committed {
                    continue;
                }

                let approvals_persisted = !window.defer_token_advance;
                if approvals_persisted && !agg.approval_telemetry.is_empty() {
                    self.emit_deferred_approval_telemetry(&agg.approval_telemetry);
                }

                if !agg.task_updates.is_empty() {
                    if let Err(e) = self
                        .persist_incremental_task_updates(
                            agg.task_updates,
                            suppress_deferred_retry_side_effects,
                        )
                        .await
                    {
                        tracing::error!(
                            drive_id = %drive_id,
                            error = %e,
                            "Failed to persist post-commit incremental task status updates"
                        );
                    }
                }

                if force_advance_on_cap {
                    self.clear_token_deferral(drive_id);
                    self.emit_log(
                        "ERROR",
                        trigger_source,
                        format!(
                            "网盘 '{}' 在游标 {} 已连续暂缓 {} 次仍存在 {} 项错误或未解析孤儿节点，达到暂缓上限，本次强制提交目录树变更并推进游标至 {} 以防永久阻塞（请排查失败文件并按需执行全量对账）",
                            window.drive.drive_name,
                            window.base_token,
                            prev_deferrals,
                            retryable_apply_errors,
                            window.new_token
                        ),
                    );
                } else if window.defer_token_advance {
                    let deferral_count = self.record_token_deferral(drive_id, &window.base_token);
                    let repeat_note = if deferral_count >= 2 {
                        format!(
                            "（同一游标 {} 已连续暂缓 {} 次，上限 {} 次）",
                            window.base_token, deferral_count, MAX_CONSECUTIVE_TOKEN_DEFERRALS
                        )
                    } else {
                        String::new()
                    };
                    self.emit_log(
                        "WARN",
                        trigger_source,
                        format!(
                            "网盘 '{}' 本轮增量同步存在 {} 项可重试错误或未解析孤儿节点，已暂缓推进游标与提交目录树变更，保持在 {} 等待下轮重试{}",
                            window.drive.drive_name,
                            retryable_apply_errors,
                            window.base_token,
                            repeat_note
                        ),
                    );
                } else {
                    self.clear_token_deferral(drive_id);
                }
                if !suppress_deferred_retry_side_effects {
                    self.emit_incremental_completion_events(
                        drive_id,
                        &window.drive.drive_name,
                        trigger_source,
                        &agg.all_reports,
                        approvals_persisted,
                    );
                }
            }

            // Release `drive_incremental_locks` before deferred Rclone/Alist and downstream dispatch.
            drop(inc_guard.take());

            if !suppress_deferred_retry_side_effects {
                if force_advance_on_cap {
                    // The initial deferred attempt already dispatched Rclone/Alist refreshes for
                    // this delta window; only forward genuinely new downstream events on cap exit.
                    window.deferred_rclone_alist = false;
                    let new_downstream: Vec<PendingTaskDownstream> = agg
                        .pending_downstream
                        .into_iter()
                        .filter(|pd| !pd.downstream_events.is_empty())
                        .collect();
                    self.dispatch_post_commit_incremental_notifications(
                        &cfg,
                        &window,
                        new_downstream,
                        effective_ctrl_ref,
                    )
                    .await;
                } else {
                    self.dispatch_post_commit_incremental_notifications(
                        &cfg,
                        &window,
                        agg.pending_downstream,
                        effective_ctrl_ref,
                    )
                    .await;
                }
            }
            let status = if !dry_run && window.defer_token_advance {
                IncrementalSyncStatus::Deferred
            } else {
                IncrementalSyncStatus::Committed
            };
            return Ok(IncrementalSyncOutcome {
                reports: agg.all_reports,
                status,
            });
        }

        drop(inc_guard.take());
        self.emit_log(
            "WARN",
            trigger_source,
            format!(
                "网盘 '{}' 增量同步因并发游标更新连续重试 {} 次仍未提交，本次暂缓退出，待下轮同步自动追平",
                initial_drive.drive_name, MAX_CAS_ATTEMPTS
            ),
        );
        Ok(IncrementalSyncOutcome {
            reports: Vec::new(),
            status: IncrementalSyncStatus::CasExhausted,
        })
    }

    async fn dispatch_post_commit_incremental_notifications(
        &self,
        cfg: &AppConfig,
        window: &StagedIncrementalWindow,
        pending_downstream: Vec<PendingTaskDownstream>,
        ctrl: Option<&JobControl>,
    ) {
        if window.deferred_rclone_alist {
            let _ = self
                .dispatch_rclone_and_alist_refresh(
                    cfg,
                    &window.rclone_hints,
                    &window.alist_refresh_paths,
                    false,
                    ctrl,
                )
                .await;
        }
        if !pending_downstream.is_empty() {
            self.dispatch_pending_downstream(pending_downstream).await;
        }
    }

    async fn fetch_and_stage_incremental_window(
        &self,
        ctx: &IncrementalRunCtx<'_>,
        lock: &tokio::sync::Mutex<()>,
    ) -> Result<IncrementalWindowOutcome> {
        let ctrl = ctx.ctrl_ref();
        let (drive, acc, watch_acc) = {
            let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
            self.load_drive_and_watch_accounts(ctx.drive_id).await?
        };
        let base_token = drive.start_page_token.clone();

        let fetch_fut = self.fetch_drive_incremental_changes(
            &drive,
            &watch_acc,
            &base_token,
            ctx.dry_run,
            ctx.trigger_source,
            ctx.inc_job_id,
        );
        let fetch_res = if let Some(c) = ctrl {
            if c.is_cancelled() {
                bail!("任务已取消");
            }
            tokio::select! {
                biased;
                _ = c.cancelled() => bail!("任务已取消"),
                res = fetch_fut => res,
            }
        } else {
            fetch_fut.await
        };
        let (new_token, raw_changes) = match fetch_res {
            Ok(pair) => pair,
            Err(e) if e.to_string().contains("INCREMENTAL_BACKLOG_OVERFLOW") => {
                crate::metrics::record_sync_incremental_overflow();
                if ctx.trigger_source == "PreTreeSyncCatchup" {
                    return Err(e);
                }
                return Ok(IncrementalWindowOutcome::Overflow {
                    drive_name: drive.drive_name,
                    err: e,
                });
            }
            Err(e) => return Err(e),
        };

        if raw_changes.is_empty() {
            if !ctx.dry_run && new_token != base_token {
                let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
                if !self
                    .advance_empty_incremental_token_cas(ctx.drive_id, &base_token, &new_token)
                    .await?
                {
                    return Ok(IncrementalWindowOutcome::Retry);
                }
            }
            self.emit_log(
                "INFO",
                ctx.trigger_source,
                format!(
                    "网盘 '{}' 无新增变更 (Token={})",
                    drive.drive_name, new_token
                ),
            );
            return Ok(IncrementalWindowOutcome::Done(Vec::new()));
        }

        let raw_len = raw_changes.len();
        let Some(pass1) = ({
            let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
            self.stage_incremental_pass1(ctx.drive_id, &base_token, raw_changes)
                .await?
        }) else {
            return Ok(IncrementalWindowOutcome::Retry);
        };
        self.report_pass1_progress(
            &drive.drive_name,
            ctx.trigger_source,
            ctx.inc_job_id,
            raw_len,
            pass1.coalesced_len,
        );

        let (mut overlay, initial_node_ids) = self
            .backfill_missing_ancestors(&drive, &watch_acc, &pass1.staged_alive, ctx.dry_run, ctrl)
            .await?;
        let Some(pass3) = ({
            let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
            self.resolve_staged_changes_pass3(
                ctx.drive_id,
                &base_token,
                &mut overlay,
                pass1.staged_alive,
                pass1.staged_deleted,
                &initial_node_ids,
            )
            .await?
        }) else {
            return Ok(IncrementalWindowOutcome::Retry);
        };

        let defer_token_advance = pass3.orphan_alive_count > 0;
        self.emit_log(
            "DEBUG",
            ctx.trigger_source,
            format!(
                "网盘 '{}' 增量解析完成：原始 {} -> 合并 {} -> 生效 {}（孤立 {}，游标 {} -> {}）",
                drive.drive_name,
                raw_len,
                pass1.coalesced_len,
                pass3.resolved_changes.len(),
                pass3.orphan_alive_count,
                base_token,
                new_token
            ),
        );
        if pass3.orphan_alive_count > 0 && !ctx.dry_run {
            self.emit_log(
                "WARN",
                "TreeHealth",
                format!(
                    "网盘 '{}' 增量更新在父链回查后仍有 {} 个无法解析的孤儿节点，已暂缓推进 start_page_token 防永久漏同步，建议执行一次「全量拉取目录树」校准",
                    drive.drive_name, pass3.orphan_alive_count
                ),
            );
        }
        let (rclone_hints, alist_refresh_paths) =
            Self::collect_refresh_hints(&pass3.resolved_changes);
        let Some(deferred_rclone_alist) = self
            .maybe_run_sync_rclone_barrier(ctx, &base_token, &rclone_hints, &alist_refresh_paths)
            .await?
        else {
            return Ok(IncrementalWindowOutcome::Retry);
        };

        Ok(IncrementalWindowOutcome::Ready(Box::new(
            StagedIncrementalWindow {
                drive,
                acc,
                base_token,
                new_token,
                overlay,
                resolved_changes: pass3.resolved_changes,
                defer_token_advance,
                rclone_hints,
                alist_refresh_paths,
                deferred_rclone_alist,
            },
        )))
    }

    async fn load_initial_incremental_context(
        &self,
        drive_id: &str,
    ) -> Result<(DriveRecord, Vec<SyncTask>, AppConfig)> {
        let drive_id_owned = drive_id.to_string();
        let (initial_drive, tasks) = self
            .db
            .run_blocking(move |db| {
                let initial_drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_owned))?;
                let tasks: Vec<SyncTask> = db
                    .list_tasks()?
                    .into_iter()
                    .filter(|t| t.enabled && t.drive_id == drive_id_owned)
                    .collect();
                Ok((initial_drive, tasks))
            })
            .await?;
        let cfg = self.db.load_config()?;
        Ok((initial_drive, tasks, cfg))
    }

    async fn check_incremental_mount_health(
        &self,
        initial_drive: &DriveRecord,
        tasks: &[SyncTask],
        cfg: &AppConfig,
        trigger_source: &str,
    ) -> Option<Vec<SyncExecutionStats>> {
        let mut mount_err_reports = Vec::new();
        for task in tasks {
            if let Err(e) = self.ensure_task_mount_healthy(task, cfg).await {
                let mut err_rep = SyncExecutionStats {
                    task_id: task.id.clone(),
                    task_name: task.name.clone(),
                    mode: trigger_source.to_string(),
                    dry_run: false,
                    ..Default::default()
                };
                err_rep.errors.push(e.to_string());
                mount_err_reports.push(err_rep);
            }
        }
        if mount_err_reports.is_empty() {
            return None;
        }
        self.emit_log(
            "WARN",
            "MountGuard",
            format!(
                "网盘 '{}' 存在掉盘拦截任务，本次暂不推进游标，待挂载恢复后自动重放",
                initial_drive.drive_name
            ),
        );
        Some(mount_err_reports)
    }

    fn setup_incremental_job(
        &self,
        initial_drive: &DriveRecord,
        trigger_source: &str,
        dry_run: bool,
        existing_job_id: Option<&str>,
        parent_ctrl: Option<&JobControl>,
    ) -> (
        Option<super::lifecycle::ActiveJobGuard>,
        Option<String>,
        Option<Arc<JobControl>>,
    ) {
        // Only surface manual/workflow/task incremental runs in active_jobs (or reuse caller's job_id)
        // so silent sub-second RealtimeWebhook / IntervalPoll updates do not flash the UI banner.
        let show_inc_job = existing_job_id.is_none()
            && matches!(
                trigger_source,
                "ManualIncremental" | "WorkflowIncremental" | "TaskIncremental"
            );
        let inc_job = if show_inc_job {
            let g = self.begin_job(
                "drive_inc",
                &initial_drive.drive_id,
                &initial_drive.drive_name,
                if dry_run {
                    "增量演练"
                } else {
                    "增量同步"
                },
                "正在拉取云端增量变更...",
            );
            if let Some(p) = parent_ctrl {
                p.link_child(&g.control());
            }
            Some(g)
        } else {
            None
        };
        let inc_job_id: Option<String> = existing_job_id
            .map(|s| s.to_string())
            .or_else(|| inc_job.as_ref().map(|g| g.id().to_string()));
        let effective_ctrl: Option<Arc<JobControl>> = if let Some(ref g) = inc_job {
            Some(g.control())
        } else if let Some(ctrl) = existing_job_id.and_then(|jid| self.get_job_control(jid)) {
            if let Some(p) = parent_ctrl {
                p.link_child(&ctrl);
            }
            Some(ctrl)
        } else if let Some(p) = parent_ctrl {
            let child = Arc::new(JobControl::new());
            p.link_child(&child);
            Some(child)
        } else {
            None
        };
        if let Some(ref jid) = inc_job_id {
            self.update_job_progress(jid, "正在拉取云端增量变更...".to_string(), 0, None);
        }
        (inc_job, inc_job_id, effective_ctrl)
    }

    async fn load_drive_and_watch_accounts(
        &self,
        drive_id: &str,
    ) -> Result<(DriveRecord, GoogleAccount, GoogleAccount)> {
        let drive_id_owned = drive_id.to_string();
        self.db
            .run_blocking(move |db| {
                let drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_owned))?;
                let acc = db
                    .get_account(&drive.account_id)?
                    .ok_or_else(|| anyhow!("Google 账号 '{}' 不存在", drive.account_id))?;
                let watch_acc = if drive.effective_watch_account_id() != drive.account_id {
                    db.get_account(drive.effective_watch_account_id())?
                        .unwrap_or_else(|| acc.clone())
                } else {
                    acc.clone()
                };
                Ok((drive, acc, watch_acc))
            })
            .await
    }

    async fn fetch_drive_incremental_changes(
        &self,
        drive: &DriveRecord,
        watch_acc: &GoogleAccount,
        base_token: &str,
        dry_run: bool,
        trigger_source: &str,
        inc_job_id: Option<&str>,
    ) -> Result<(String, Vec<DriveChangeEntry>)> {
        // Guard against massive single-threaded `changes.list` backlogs (e.g. >20,000 changes after bulk dedupe/move)
        let max_inc_pages = if !dry_run && drive.is_team_drive {
            Some(20usize)
        } else {
            None
        };
        self.gdrive
            .drive()
            .fetch_incremental_changes_with_progress(
                watch_acc,
                &drive.drive_id,
                drive.is_team_drive,
                base_token,
                max_inc_pages,
                |pages, cnt| {
                    self.report_incremental_fetch_progress(
                        &drive.drive_name,
                        trigger_source,
                        inc_job_id,
                        pages,
                        cnt,
                    );
                },
            )
            .await
    }

    fn report_incremental_fetch_progress(
        &self,
        drive_name: &str,
        trigger_source: &str,
        inc_job_id: Option<&str>,
        pages: usize,
        cnt: usize,
    ) {
        if let Some(jid) = inc_job_id {
            self.update_job_progress(
                jid,
                format!(
                    "正在拉取云端增量变更：第 {} 页（累计 {} 条）...",
                    pages, cnt
                ),
                cnt,
                None,
            );
        } else if pages == 3 || pages.is_multiple_of(5) {
            self.emit_log(
                "INFO",
                trigger_source,
                format!(
                    "网盘 '{}' 正在追平大量云端变更：已拉取第 {} 页（累计 {} 条）...",
                    drive_name, pages, cnt
                ),
            );
        }
    }

    async fn handle_incremental_backlog_overflow(
        &self,
        ctx: &IncrementalRunCtx<'_>,
        drive_name: &str,
        overflow_err: &anyhow::Error,
    ) -> Result<Vec<SyncExecutionStats>> {
        self.emit_log(
            "WARN",
            ctx.trigger_source,
            format!(
                "网盘 '{}' 待追平云端变更超过 20,000 条（{}），自动切换为多流并发重建目录树以快速推进游标...",
                drive_name, overflow_err
            ),
        );
        if let Some(jid) = ctx.inc_job_id {
            self.update_job_progress(
                jid,
                "待追平变更超 2 万条，切换为多流并发重建目录树...".to_string(),
                0,
                None,
            );
        }
        let outcome = self
            .pull_drive_full_tree_two_phase_with_control(
                ctx.drive_id,
                ctx.inc_job_id,
                false,
                true,
                false,
                ctx.ctrl_ref(),
            )
            .await?
            .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;

        if let Some(jid) = ctx.inc_job_id {
            self.update_job_progress(
                jid,
                format!("目录树重建完成，正在对账 {} 个任务...", ctx.tasks.len()),
                0,
                None,
            );
        }

        let (_, reconciled, pending_downstream) = self
            .reconcile_tasks_after_tree_rebuild(
                ctx.drive_id,
                outcome,
                ctx.tasks.to_vec(),
                ctx.cfg,
                ctx.ctrl_ref(),
            )
            .await?;

        if !pending_downstream.is_empty() {
            self.dispatch_pending_downstream(pending_downstream).await;
        }
        Ok(reconciled)
    }

    async fn advance_empty_incremental_token_cas(
        &self,
        drive_id: &str,
        base_token: &str,
        new_token: &str,
    ) -> Result<bool> {
        let cur_token = self
            .db
            .get_drive(drive_id)
            .await?
            .map(|d| d.start_page_token)
            .unwrap_or_default();
        if cur_token != base_token {
            return Ok(false);
        }
        self.db
            .refresh_drive_stats_and_token(drive_id, new_token)
            .await?;
        Ok(true)
    }

    async fn stage_incremental_pass1(
        &self,
        drive_id: &str,
        base_token: &str,
        raw_changes: Vec<DriveChangeEntry>,
    ) -> Result<Option<Pass1StagedBatch>> {
        let drive_id_owned = drive_id.to_string();
        let base_token_owned = base_token.to_string();
        self.db
            .run_blocking(move |db| {
                Self::stage_incremental_pass1_blocking(
                    &db,
                    &drive_id_owned,
                    &base_token_owned,
                    raw_changes,
                )
            })
            .await
    }

    fn stage_incremental_pass1_blocking(
        db: &BlockingReadDb,
        drive_id: &str,
        base_token: &str,
        raw_changes: Vec<DriveChangeEntry>,
    ) -> Result<Option<Pass1StagedBatch>> {
        let cur_token = db
            .get_drive(drive_id)?
            .map(|d| d.start_page_token)
            .unwrap_or_default();
        if cur_token != base_token {
            return Ok(None);
        }
        let self_upload_ids: Vec<&str> = raw_changes
            .iter()
            .filter_map(|ch| ch.node.as_ref().map(|n| n.id.as_str()))
            .collect();
        let self_uploads = db
            .get_self_upload_md5s_batch(&self_upload_ids)
            .unwrap_or_default();
        let filtered_raw: Vec<DriveChangeEntry> = raw_changes
            .into_iter()
            .filter(|ch| {
                ch.node.as_ref().is_none_or(|n| {
                    !BlockingReadDb::is_self_upload_match(&self_uploads, &n.id, &n.md5_checksum)
                })
            })
            .collect();
        let coalesced = Self::coalesce_raw_changes(filtered_raw);
        let coalesced_len = coalesced.len();
        let coalesced_ids: Vec<&str> = coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
        let mut old_snapshots = db.get_nodes_with_paths_batch(&coalesced_ids)?;
        let mut staged_alive: Vec<StagedChange> = Vec::new();
        let mut staged_deleted: Vec<StagedChange> = Vec::new();
        for ch in coalesced {
            let (old_node, old_path) = match old_snapshots.remove(&ch.file_id) {
                Some((n, p)) => (Some(n), p),
                None => (None, None),
            };
            let is_dir = ch
                .node
                .as_ref()
                .map(|n| n.is_dir)
                .or_else(|| old_node.as_ref().map(|o| o.is_dir))
                .unwrap_or(false);
            let (old_parent_id, old_name, old_md5, old_size) = old_node
                .as_ref()
                .map(|o| {
                    (
                        o.parent_id.clone(),
                        o.name.clone(),
                        o.md5_checksum.clone(),
                        o.size,
                    )
                })
                .unwrap_or_default();

            let sc = StagedChange {
                entry: ch,
                is_dir,
                old_path,
                old_parent_id,
                old_name,
                old_md5,
                old_size,
            };
            if sc.entry.removed_or_trashed {
                staged_deleted.push(sc);
            } else {
                staged_alive.push(sc);
            }
        }
        staged_alive.sort_by_key(|sc| !sc.is_dir);
        Ok(Some(Pass1StagedBatch {
            coalesced_len,
            staged_alive,
            staged_deleted,
        }))
    }

    fn report_pass1_progress(
        &self,
        drive_name: &str,
        trigger_source: &str,
        inc_job_id: Option<&str>,
        raw_len: usize,
        coalesced_len: usize,
    ) {
        if let Some(jid) = inc_job_id {
            self.update_job_progress(
                jid,
                format!("正在处理 {} 条归并变更...", coalesced_len),
                0,
                Some(coalesced_len),
            );
        }
        self.emit_log(
            "INFO",
            trigger_source,
            format!(
                "网盘 '{}' 收到 {} 条变更（归并后 {} 条），开始两阶段路径解析...",
                drive_name, raw_len, coalesced_len
            ),
        );
    }

    pub(super) async fn backfill_missing_ancestors(
        &self,
        drive: &DriveRecord,
        watch_acc: &GoogleAccount,
        staged_alive: &[StagedChange],
        dry_run: bool,
        ctrl: Option<&JobControl>,
    ) -> Result<(StagedTreeOverlay, Vec<Option<String>>)> {
        if ctrl.is_some_and(|c| c.is_cancelled()) {
            bail!("任务已取消");
        }
        let mut overlay = StagedTreeOverlay::default();
        for sc in staged_alive {
            if let Some(ref node) = sc.entry.node {
                overlay.upsert(node.clone());
            }
        }

        const MAX_BACKFILL_CALLS_PER_BATCH: usize = 64;
        const MAX_BACKFILL_HOPS_PER_NODE: usize = 32;
        let mut backfill_calls = 0usize;
        let mut backfilled_ancestors = 0usize;
        let mut failed_parent_ids: HashSet<String> = HashSet::new();
        let mut processed_parent_ids: HashSet<String> = HashSet::new();

        let initial_node_ids: Vec<Option<String>> = staged_alive
            .iter()
            .map(|sc| sc.entry.node.as_ref().map(|n| n.id.clone()))
            .collect();
        let (mut overlay, initial_paths) = {
            let ids = initial_node_ids.clone();
            self.db
                .run_blocking(move |bdb| {
                    let paths = overlay.resolve_node_paths_batch_cached(&bdb, &ids)?;
                    Ok((overlay, paths))
                })
                .await?
        };

        for (idx, sc) in staged_alive.iter().enumerate() {
            if ctrl.is_some_and(|c| c.is_cancelled()) {
                bail!("任务已取消");
            }
            if backfill_calls >= MAX_BACKFILL_CALLS_PER_BATCH {
                break;
            }
            let Some(ref node) = sc.entry.node else {
                continue;
            };
            if initial_paths.get(idx).and_then(|p| p.as_ref()).is_some() {
                continue;
            }
            let mut cur_pid = node.parent_id.clone();
            let mut hops = 0usize;
            let mut local_visited: HashSet<String> = HashSet::new();
            let mut walk_pids: Vec<(String, bool)> = Vec::new();
            let mut chain_completed = false;
            while !cur_pid.is_empty()
                && cur_pid != drive.drive_id
                && hops < MAX_BACKFILL_HOPS_PER_NODE
                && backfill_calls < MAX_BACKFILL_CALLS_PER_BATCH
            {
                if ctrl.is_some_and(|c| c.is_cancelled()) {
                    bail!("任务已取消");
                }
                if failed_parent_ids.contains(&cur_pid)
                    || overlay.has_resolved_path(&cur_pid)
                    || processed_parent_ids.contains(&cur_pid)
                    || !local_visited.insert(cur_pid.clone())
                {
                    chain_completed = true;
                    break;
                }
                let drive_id_q = drive.drive_id.clone();
                let cur_pid_q = cur_pid.clone();
                let failed_q = failed_parent_ids.clone();
                let remaining_hops = MAX_BACKFILL_HOPS_PER_NODE - hops;
                let had_full_budget = remaining_hops == MAX_BACKFILL_HOPS_PER_NODE;
                let (ov_back, missing_pid, walked_hops) = self
                    .db
                    .run_blocking(move |bdb| {
                        let (missing, walked) = overlay.find_first_missing_ancestor(
                            &bdb,
                            &drive_id_q,
                            &cur_pid_q,
                            remaining_hops,
                            &failed_q,
                        )?;
                        Ok((overlay, missing, walked))
                    })
                    .await?;
                overlay = ov_back;
                hops += walked_hops;
                let Some(fetch_pid) = missing_pid else {
                    walk_pids.push((cur_pid.clone(), had_full_budget));
                    if walked_hops < remaining_hops {
                        chain_completed = true;
                    }
                    break;
                };
                if failed_parent_ids.contains(&fetch_pid)
                    || processed_parent_ids.contains(&fetch_pid)
                    || (fetch_pid != cur_pid && !local_visited.insert(fetch_pid.clone()))
                {
                    walk_pids.push((cur_pid.clone(), had_full_budget));
                    chain_completed = true;
                    break;
                }
                backfill_calls += 1;
                let gdrive_drive = self.gdrive.drive();
                let fetch_fut = gdrive_drive.fetch_file_node_by_id(
                    watch_acc,
                    &drive.drive_id,
                    drive.is_team_drive,
                    &fetch_pid,
                );
                let fetch_res = if let Some(c) = ctrl {
                    if c.is_cancelled() {
                        bail!("任务已取消");
                    }
                    tokio::select! {
                        biased;
                        _ = c.cancelled() => bail!("任务已取消"),
                        res = fetch_fut => res,
                    }
                } else {
                    fetch_fut.await
                };
                match fetch_res {
                    Ok(Some(parent_node)) => {
                        let next_pid = parent_node.parent_id.clone();
                        overlay.upsert_backfilled_ancestor(parent_node);
                        backfilled_ancestors += 1;
                        walk_pids.push((cur_pid.clone(), had_full_budget));
                        if fetch_pid != cur_pid {
                            walk_pids.push((fetch_pid, false));
                        }
                        cur_pid = next_pid;
                        hops += 1;
                    }
                    Ok(None) | Err(_) => {
                        failed_parent_ids.insert(fetch_pid);
                        walk_pids.push((cur_pid.clone(), had_full_budget));
                        chain_completed = true;
                        break;
                    }
                }
            }
            if cur_pid.is_empty() || cur_pid == drive.drive_id {
                chain_completed = true;
            }
            for (pid, had_full_budget) in walk_pids {
                if chain_completed || had_full_budget {
                    processed_parent_ids.insert(pid);
                }
            }
        }
        if backfilled_ancestors > 0 && !dry_run {
            self.emit_log(
                "INFO",
                "TreeHealth",
                format!(
                    "网盘 '{}' 增量更新主动回查补齐了 {} 个缺失祖先目录节点",
                    drive.drive_name, backfilled_ancestors
                ),
            );
        }
        Ok((overlay, initial_node_ids))
    }

    async fn resolve_staged_changes_pass3(
        &self,
        drive_id: &str,
        base_token: &str,
        overlay: &mut StagedTreeOverlay,
        staged_alive: Vec<StagedChange>,
        mut staged_deleted: Vec<StagedChange>,
        initial_node_ids: &[Option<String>],
    ) -> Result<Option<Pass3ResolvedBatch>> {
        staged_deleted.sort_by(|a, b| {
            let la = a.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
            let lb = b.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
            la.cmp(&lb)
        });

        let mut deleted_dir_ancestors = AncestorPrefixSet::new();
        let mut kept_deleted = Vec::with_capacity(staged_deleted.len());
        let mut deleted_dir_ids_to_count: Vec<String> = Vec::new();
        for sc in staged_deleted {
            let Some(ref op) = sc.old_path else {
                // Created & trashed within one debounce window (never existed in tree) -> clean no-op
                continue;
            };
            if deleted_dir_ancestors.has_strict_ancestor(op) {
                continue;
            }
            if sc.is_dir {
                deleted_dir_ids_to_count.push(sc.entry.file_id.clone());
                overlay.mark_deleted_dir(sc.entry.file_id.clone());
                deleted_dir_ancestors.insert(op);
            } else {
                overlay.mark_deleted_file(sc.entry.file_id.clone());
            }
            kept_deleted.push(sc);
        }

        let drive_id_owned = drive_id.to_string();
        let base_token_owned = base_token.to_string();
        let node_ids_owned = initial_node_ids.to_vec();
        let mut overlay_moved = std::mem::take(overlay);
        let (ov_back, cas_ok, final_paths, deleted_subtree_counts) = self
            .db
            .run_blocking(move |bdb| {
                let cur_token = bdb
                    .get_drive(&drive_id_owned)?
                    .map(|d| d.start_page_token)
                    .unwrap_or_default();
                if cur_token != base_token_owned {
                    return Ok((overlay_moved, false, Vec::new(), HashMap::new()));
                }
                let final_paths =
                    overlay_moved.resolve_node_paths_batch_cached(&bdb, &node_ids_owned)?;
                let mut counts = HashMap::with_capacity(deleted_dir_ids_to_count.len());
                for fid in deleted_dir_ids_to_count {
                    let c = bdb.count_subtree_files(&fid).unwrap_or(0);
                    counts.insert(fid, c);
                }
                Ok((overlay_moved, true, final_paths, counts))
            })
            .await?;
        *overlay = ov_back;
        if !cas_ok {
            return Ok(None);
        }

        let mut orphan_alive_count = 0usize;
        let mut resolved_changes = Vec::with_capacity(staged_alive.len() + kept_deleted.len());
        for (sc, new_path) in staged_alive.into_iter().zip(final_paths) {
            if new_path.is_none() && sc.entry.node.is_some() {
                orphan_alive_count += 1;
            }
            resolved_changes.push(ResolvedCloudChange {
                file_id: sc.entry.file_id,
                is_dir: sc.is_dir,
                old_path: sc.old_path,
                new_path,
                old_parent_id: sc.old_parent_id,
                old_name: sc.old_name,
                old_md5: sc.old_md5,
                old_size: sc.old_size,
                new_node: sc.entry.node,
                deleted_subtree_files: 0,
            });
        }
        for sc in kept_deleted {
            let deleted_subtree_files = if sc.is_dir {
                deleted_subtree_counts
                    .get(&sc.entry.file_id)
                    .copied()
                    .unwrap_or(0)
            } else {
                0
            };
            resolved_changes.push(ResolvedCloudChange {
                file_id: sc.entry.file_id,
                is_dir: sc.is_dir,
                old_path: sc.old_path,
                new_path: None,
                old_parent_id: sc.old_parent_id,
                old_name: sc.old_name,
                old_md5: sc.old_md5,
                old_size: sc.old_size,
                new_node: None,
                deleted_subtree_files,
            });
        }
        Ok(Some(Pass3ResolvedBatch {
            resolved_changes,
            orphan_alive_count,
        }))
    }

    fn collect_refresh_hints(
        resolved_changes: &[ResolvedCloudChange],
    ) -> (Vec<RcloneRefreshHint>, Vec<(String, bool)>) {
        let mut rclone_hints: Vec<RcloneRefreshHint> = Vec::new();
        let mut alist_refresh_paths: Vec<(String, bool)> = Vec::new();
        for rc in resolved_changes {
            // Skip pure permission/attribute touches (same path, unchanged MD5/size, or untouched dir)
            // so bulk permission storms never flood Rclone/Alist or trigger root recursive refreshes.
            if is_pure_attribute_touch(
                rc.is_dir,
                rc.old_path.as_deref(),
                rc.new_path.as_deref(),
                &rc.old_md5,
                rc.old_size,
                rc.new_node.as_ref(),
            ) {
                continue;
            }
            if let Some(ref op) = rc.old_path {
                rclone_hints.push(RcloneRefreshHint {
                    path: op.clone(),
                    is_dir: rc.is_dir,
                    is_deleted: true,
                });
                alist_refresh_paths.push((op.clone(), rc.is_dir));
            }
            if let Some(ref np) = rc.new_path {
                rclone_hints.push(RcloneRefreshHint {
                    path: np.clone(),
                    is_dir: rc.is_dir,
                    is_deleted: false,
                });
                alist_refresh_paths.push((np.clone(), rc.is_dir));
            }
        }
        (rclone_hints, alist_refresh_paths)
    }

    async fn maybe_run_sync_rclone_barrier(
        &self,
        ctx: &IncrementalRunCtx<'_>,
        base_token: &str,
        rclone_hints: &[RcloneRefreshHint],
        alist_refresh_paths: &[(String, bool)],
    ) -> Result<Option<bool>> {
        if ctx.dry_run || rclone_hints.is_empty() {
            return Ok(Some(false));
        }
        // Consecutive deferred retries replay the same `base_token` delta window; skip
        // redundant Rclone/Alist refreshes that already ran on the initial attempt.
        if self.consecutive_token_deferral_count(ctx.drive_id, base_token) >= 1 {
            return Ok(Some(false));
        }
        if !should_use_sync_rclone_barrier(ctx.tasks, ctx.cfg) {
            return Ok(Some(true));
        }
        // Run Rclone barrier wait + Alist refresh OUTSIDE `drive_locks` while ensuring
        // Rclone barrier completes BEFORE local-mount tasks read from mount.
        self.dispatch_rclone_and_alist_refresh(
            ctx.cfg,
            rclone_hints,
            alist_refresh_paths,
            true,
            ctx.ctrl_ref(),
        )
        .await?;
        let cur_token = self
            .db
            .get_drive(ctx.drive_id)
            .await?
            .map(|d| d.start_page_token)
            .unwrap_or_default();
        if cur_token != base_token {
            return Ok(None);
        }
        Ok(Some(false))
    }

    async fn build_cas_apply_snapshot(
        &self,
        drive_id: &str,
        base_token: &str,
        resolved_changes: &mut Vec<ResolvedCloudChange>,
        overlay: &mut StagedTreeOverlay,
        monitor_prefixes: Vec<String>,
    ) -> Result<Option<IncrementalApplySnapshot>> {
        let drive_id_owned = drive_id.to_string();
        let base_token_owned = base_token.to_string();
        let changes_moved = std::mem::take(resolved_changes);
        let mut ov_moved = std::mem::take(overlay);
        let (changes_back, ov_back, snapshot_opt) = self
            .db
            .run_blocking(move |bdb| {
                let cur_token = bdb
                    .get_drive(&drive_id_owned)?
                    .map(|d| d.start_page_token)
                    .unwrap_or_default();
                if cur_token != base_token_owned {
                    return Ok((changes_moved, ov_moved, None));
                }
                let snap = Self::build_incremental_apply_snapshot_with_prefixes(
                    &bdb,
                    &drive_id_owned,
                    &changes_moved,
                    &mut ov_moved,
                    Some(&monitor_prefixes),
                );
                Ok((changes_moved, ov_moved, Some(snap)))
            })
            .await?;
        *resolved_changes = changes_back;
        *overlay = ov_back;
        Ok(snapshot_opt)
    }

    async fn plan_incremental_tasks_before_commit(
        &self,
        ctx: &IncrementalRunCtx<'_>,
        window: &StagedIncrementalWindow,
        apply_snapshot: &IncrementalApplySnapshot,
    ) -> Result<PreCommitTaskPlanAggregate> {
        let mut agg = PreCommitTaskPlanAggregate {
            planned_tasks: Vec::new(),
            pending_approval_batches: Vec::new(),
            uploaded_meta_nodes: Vec::new(),
        };
        let mut cached_read_pool: Option<ResolvedReadPool> = None;
        let mut contended_tasks: Vec<(SyncTask, Vec<PathBuf>)> = Vec::new();

        // Ready-first pass: plan immediately available tasks without waiting on contended tasks.
        // Never hold one task's `strm_dir_locks` while acquiring another task's lock.
        let effective_ctrl = ctx.ctrl_ref();
        for task in ctx.tasks.iter().cloned() {
            if effective_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
                bail!("任务已取消");
            }
            if ctx.dry_run {
                self.plan_single_incremental_task(
                    ctx,
                    window,
                    apply_snapshot,
                    IncrementalTaskTarget {
                        task,
                        fs_guard: None,
                        task_roots: Vec::new(),
                    },
                    &mut cached_read_pool,
                    &mut agg,
                )
                .await?;
                continue;
            }
            let task_roots = Self::collect_task_strm_roots(&task);
            if task_roots.is_empty() {
                self.plan_single_incremental_task(
                    ctx,
                    window,
                    apply_snapshot,
                    IncrementalTaskTarget {
                        task,
                        fs_guard: None,
                        task_roots,
                    },
                    &mut cached_read_pool,
                    &mut agg,
                )
                .await?;
                continue;
            }
            if let Some(fs_guard) = self.try_lock_for_strm_dirs(&task_roots) {
                self.plan_single_incremental_task(
                    ctx,
                    window,
                    apply_snapshot,
                    IncrementalTaskTarget {
                        task,
                        fs_guard: Some(fs_guard),
                        task_roots,
                    },
                    &mut cached_read_pool,
                    &mut agg,
                )
                .await?;
            } else {
                contended_tasks.push((task, task_roots));
            }
        }

        // Contended pass: await per-task `strm_dir_locks` for remaining tasks one at a time.
        for (task, task_roots) in contended_tasks {
            if effective_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
                bail!("任务已取消");
            }
            let fs_guard = self
                .lock_for_strm_dirs_cancellable(&task_roots, effective_ctrl)
                .await?;
            self.plan_single_incremental_task(
                ctx,
                window,
                apply_snapshot,
                IncrementalTaskTarget {
                    task,
                    fs_guard: Some(fs_guard),
                    task_roots,
                },
                &mut cached_read_pool,
                &mut agg,
            )
            .await?;
        }

        Ok(agg)
    }

    async fn plan_single_incremental_task(
        &self,
        ctx: &IncrementalRunCtx<'_>,
        window: &StagedIncrementalWindow,
        apply_snapshot: &IncrementalApplySnapshot,
        target: IncrementalTaskTarget,
        cached_read_pool: &mut Option<ResolvedReadPool>,
        agg: &mut PreCommitTaskPlanAggregate,
    ) -> Result<()> {
        let IncrementalTaskTarget {
            task,
            fs_guard,
            task_roots,
        } = target;
        let planned = self
            .plan_task_local_changes_snapshot(
                &task,
                &window.drive,
                &window.resolved_changes,
                apply_snapshot,
                ctx.trigger_source,
                ctx.dry_run,
            )
            .await?;

        // Drop per-task `strm_dir_locks` BEFORE metadata downloads and uploads.
        drop(fs_guard);

        let lock_roots = if !ctx.dry_run && !task_roots.is_empty() {
            Some(task_roots.as_slice())
        } else {
            None
        };
        let (local_out, approval_batches, mut up_nodes) = self
            .run_task_pre_commit_transfers(
                TaskDeferredTransferCtx {
                    task: &task,
                    acc: &window.acc,
                    drive: &window.drive,
                    dry_run: ctx.dry_run,
                    lock_roots,
                    job_id: ctx.inc_job_id,
                    task_ctrl: ctx.effective_ctrl,
                },
                planned,
                cached_read_pool,
            )
            .await?;

        agg.pending_approval_batches.extend(approval_batches);
        agg.uploaded_meta_nodes.append(&mut up_nodes);
        agg.planned_tasks.push(PlannedIncrementalTask {
            task,
            task_roots,
            local_out,
        });
        Ok(())
    }

    async fn apply_committed_incremental_tasks(
        &self,
        ctx: &IncrementalRunCtx<'_>,
        window: &StagedIncrementalWindow,
        planned_tasks: Vec<PlannedIncrementalTask>,
        skip_local_deletes: bool,
    ) -> Result<TaskApplyAggregate> {
        let mut agg = TaskApplyAggregate {
            all_reports: Vec::new(),
            pending_downstream: Vec::new(),
            task_updates: Vec::new(),
            delete_events: Vec::new(),
            approval_telemetry: Vec::new(),
        };
        let mut contended_tasks: Vec<PlannedIncrementalTask> = Vec::new();

        for item in planned_tasks {
            if ctx.dry_run || item.task_roots.is_empty() {
                self.apply_single_committed_incremental_task(
                    ctx,
                    window,
                    item,
                    skip_local_deletes,
                    None,
                    &mut agg,
                )
                .await;
                continue;
            }
            if let Some(fs_guard) = self.try_lock_for_strm_dirs(&item.task_roots) {
                self.apply_single_committed_incremental_task(
                    ctx,
                    window,
                    item,
                    skip_local_deletes,
                    Some(fs_guard),
                    &mut agg,
                )
                .await;
            } else {
                contended_tasks.push(item);
            }
        }

        // Acquire per-task `strm_dir_locks` without holding `drive_locks` to preserve lock ordering.
        for item in contended_tasks {
            let fs_guard = self.lock_for_strm_dirs(&item.task_roots).await;
            self.apply_single_committed_incremental_task(
                ctx,
                window,
                item,
                skip_local_deletes,
                Some(fs_guard),
                &mut agg,
            )
            .await;
        }

        Ok(agg)
    }

    async fn persist_incremental_task_updates(
        &self,
        task_updates: Vec<(SyncTask, SyncExecutionStats)>,
        skip_history: bool,
    ) -> Result<()> {
        if task_updates.is_empty() {
            return Ok(());
        }
        self.db
            .run_blocking_write(move |db| {
                for (task, rep) in &task_updates {
                    let _ =
                        db.update_task_run_status(&task.id, task.last_run_at, &task.last_status);
                    if !skip_history {
                        let _ = db.append_history(rep);
                    }
                }
                Ok(())
            })
            .await
    }

    async fn apply_single_committed_incremental_task(
        &self,
        ctx: &IncrementalRunCtx<'_>,
        window: &StagedIncrementalWindow,
        item: PlannedIncrementalTask,
        skip_local_deletes: bool,
        fs_guard: Option<StrmDirLockGuard>,
        agg: &mut TaskApplyAggregate,
    ) {
        let PlannedIncrementalTask {
            mut task,
            local_out,
            ..
        } = item;
        let (rep, pd, actual_net_deletes, approval_telemetry) = match self
            .apply_committed_task_local_changes(
                &task,
                &window.drive,
                ctx.cfg,
                ctx.dry_run,
                skip_local_deletes,
                local_out,
            )
            .await
        {
            Ok(quad) => quad,
            Err(e) => {
                let err_msg = format!("本地落盘失败: {}", e);
                self.emit_log(
                    "ERROR",
                    ctx.trigger_source,
                    format!("任务 '{}' {}", task.name, err_msg),
                );
                let mut fallback = SyncExecutionStats {
                    task_id: task.id.clone(),
                    task_name: task.name.clone(),
                    mode: ctx.trigger_source.to_string(),
                    dry_run: ctx.dry_run,
                    ..Default::default()
                };
                fallback.errors.push(err_msg);
                (fallback, None, 0, None)
            }
        };
        drop(fs_guard);

        if let Some(telemetry) = approval_telemetry {
            agg.approval_telemetry.push(telemetry);
        }

        if actual_net_deletes > 0 {
            agg.delete_events.push(crate::db::IncrementalDeleteEvent {
                task_id: task.id.clone(),
                net_deletes: actual_net_deletes,
                recorded_at: Utc::now().timestamp(),
                window_secs: super::INCREMENTAL_DELETE_WINDOW.as_secs() as i64,
            });
        }
        if let Some(pd) = pd {
            agg.pending_downstream.push(pd);
        }
        let has_effective_activity = rep.strm_created > 0
            || rep.strm_updated > 0
            || rep.strm_deleted > 0
            || rep.folders_fast_deleted > 0
            || rep.meta_downloaded > 0
            || rep.meta_uploaded > 0
            || rep.meta_deleted_or_gc > 0
            || rep.duplicate_siblings_spared > 0
            || rep.wash_upgrades_refreshed > 0
            || rep.circuit_breaker_triggered
            || !rep.errors.is_empty();
        if !ctx.dry_run && has_effective_activity {
            task.last_run_at = Some(Utc::now());
            task.last_status = format!(
                "{}: +{} / ~{} / -{} STRM",
                ctx.trigger_source, rep.strm_created, rep.strm_updated, rep.strm_deleted
            );
            agg.task_updates.push((task, rep.clone()));
        }
        agg.all_reports.push(rep);
    }

    async fn commit_incremental_batch_cas(
        &self,
        drive_id: &str,
        window: &mut StagedIncrementalWindow,
        uploaded_meta_nodes: Vec<CloudNode>,
        pending_approval_batches: Vec<PendingApprovalBatch>,
        delete_events: Vec<crate::db::IncrementalDeleteEvent>,
    ) -> Result<bool> {
        let cur_token = self
            .db
            .get_drive(drive_id)
            .await?
            .map(|d| d.start_page_token)
            .unwrap_or_default();
        if cur_token != window.base_token {
            return Ok(false);
        }
        let defer_token_advance = window.defer_token_advance;
        let (ordered_upserts, deleted_dir_ids, deleted_file_ids, token_opt, approvals, del_events) =
            if defer_token_advance {
                // Keep `gd_nodes` deletes, `start_page_token`, and unpersisted approvals deferred
                // at `base_token`, while persisting `uploaded_meta_nodes` already sent to Google
                // Drive and `delete_events` for local STRM deletes that already executed on disk.
                (
                    uploaded_meta_nodes,
                    Vec::new(),
                    Vec::new(),
                    None,
                    Vec::new(),
                    delete_events,
                )
            } else {
                let mut overlay = std::mem::take(&mut window.overlay);
                for up_node in uploaded_meta_nodes {
                    overlay.upsert(up_node);
                }
                (
                    overlay.ordered_upserts(),
                    overlay.deleted_dir_ids,
                    overlay.deleted_file_ids,
                    Some(window.new_token.clone()),
                    pending_approval_batches,
                    delete_events,
                )
            };
        if defer_token_advance && ordered_upserts.is_empty() && del_events.is_empty() {
            return Ok(true);
        }
        let drive_id_owned = drive_id.to_string();
        self.db
            .run_blocking_write(move |db| {
                let side_effects = crate::db::IncrementalCommitSideEffects {
                    pending_approvals: &approvals,
                    delete_events: &del_events,
                };
                db.commit_incremental_batch(
                    &drive_id_owned,
                    &ordered_upserts,
                    &deleted_dir_ids,
                    &deleted_file_ids,
                    token_opt.as_deref(),
                    &side_effects,
                )
            })
            .await?;
        Ok(true)
    }

    fn emit_incremental_completion_events(
        &self,
        drive_id: &str,
        drive_name: &str,
        trigger_source: &str,
        all_reports: &[SyncExecutionStats],
        approvals_persisted: bool,
    ) {
        if trigger_source == "WorkflowIncremental" {
            return;
        }
        let total_created: usize = all_reports.iter().map(|r| r.strm_created).sum();
        let total_deleted: usize = all_reports.iter().map(|r| r.strm_deleted).sum();
        let any_cb = approvals_persisted && all_reports.iter().any(|r| r.circuit_breaker_triggered);
        self.emit_internal_event(
            "drive_push_completed",
            Some(drive_id.to_string()),
            None,
            serde_json::json!({
                "drive_id": drive_id,
                "drive_name": drive_name,
                "trigger_source": trigger_source,
                "strm_created": total_created,
                "strm_deleted": total_deleted,
            }),
        );
        if any_cb {
            self.emit_internal_event(
                "circuit_breaker_triggered",
                Some(drive_id.to_string()),
                None,
                serde_json::json!({
                    "drive_id": drive_id,
                    "drive_name": drive_name,
                }),
            );
        }
    }

    pub(super) async fn dispatch_rclone_and_alist_refresh(
        &self,
        cfg: &AppConfig,
        rclone_hints: &[RcloneRefreshHint],
        alist_refresh_paths: &[(String, bool)],
        sync_barrier: bool,
        ctrl: Option<&JobControl>,
    ) -> Result<()> {
        if ctrl.is_some_and(|c| c.is_cancelled()) {
            bail!("任务已取消");
        }
        let rclone_fut = async {
            let rc_report = self
                .dispatcher
                .notify_rclone_report_with_control(
                    &cfg.rclone_shared_mappings,
                    &cfg.rclone_targets,
                    rclone_hints,
                    sync_barrier,
                    ctrl,
                )
                .await;
            let did_rclone = !rc_report.is_empty();
            for (is_failure, msg) in rc_report.into_classified_logs() {
                let level = if is_failure { "WARN" } else { "INFO" };
                self.emit_log(level, "Rclone", msg);
            }
            if sync_barrier && did_rclone && cfg.server.rclone_wait_seconds > 0 {
                sleep_cancellable(
                    Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
                    ctrl,
                )
                .await?;
            }
            Ok::<(), anyhow::Error>(())
        };
        let alist_fut = async {
            let alist_report = self
                .dispatcher
                .notify_alist_report_with_control(&cfg.alist_targets, alist_refresh_paths, ctrl)
                .await;
            for (is_failure, msg) in alist_report.into_classified_logs() {
                let level = if is_failure { "WARN" } else { "INFO" };
                self.emit_log(level, "Alist", msg);
            }
        };
        if let Some(c) = ctrl {
            tokio::select! {
                biased;
                _ = c.cancelled() => bail!("任务已取消"),
                (rclone_res, ()) = async { tokio::join!(rclone_fut, alist_fut) } => {
                    rclone_res?;
                }
            }
        } else {
            let (rclone_res, ()) = tokio::join!(rclone_fut, alist_fut);
            rclone_res?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod ancestor_pruning_bench {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::{DriveChangeEntry, GoogleDriveHub};
    use crate::integrations::{
        optimize_deep_refresh_paths, optimize_downstream_events, IntegrationDispatcher,
    };

    #[tokio::test]
    #[ignore]
    async fn bench_ancestor_pruning_5000_paths() {
        const DIR_ANCESTORS: usize = 1_000;
        const CHILD_PATHS: usize = 4_000;

        let mut downstream_events = Vec::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
        for i in 0..DIR_ANCESTORS {
            downstream_events.push(DownstreamChangeEvent {
                action: "delete".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: format!("/Drive/Shows/Show{:04}", i),
                local_path: format!("/Media/Shows/Show{:04}", i),
                file_size: 0,
            });
        }
        for i in 0..CHILD_PATHS {
            let (cloud_rel_path, local_path) = if i % 2 == 0 {
                let d = i % DIR_ANCESTORS;
                (
                    format!("/Drive/Shows/Show{:04}/Season 1/E{:04}.mkv", d, i),
                    format!("/Media/Shows/Show{:04}/Season 1/E{:04}.strm", d, i),
                )
            } else {
                (
                    format!("/Drive/Movies/Movie{:04}/Feature.mkv", i),
                    format!("/Media/Movies/Movie{:04}/Feature.strm", i),
                )
            };
            downstream_events.push(DownstreamChangeEvent {
                action: "delete".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path,
                local_path,
                file_size: 1024,
            });
        }

        let protected = vec!["/Media/Shows".to_string(), "/Media/Movies".to_string()];
        let t0 = Instant::now();
        let opt_events = optimize_downstream_events(&downstream_events, &protected);
        let events_ms = t0.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(opt_events.len(), DIR_ANCESTORS + CHILD_PATHS / 2);

        let mut deep_paths = HashSet::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
        for i in 0..DIR_ANCESTORS {
            deep_paths.insert(format!("/Media/Shows/Show{:04}", i));
        }
        for i in 0..CHILD_PATHS {
            if i % 2 == 0 {
                let d = i % DIR_ANCESTORS;
                deep_paths.insert(format!("/Media/Shows/Show{:04}/Season 1/E{:04}.strm", d, i));
            } else {
                deep_paths.insert(format!("/Media/Movies/Movie{:04}/Feature.strm", i));
            }
        }
        let t1 = Instant::now();
        let opt_deep = optimize_deep_refresh_paths(&deep_paths, &protected);
        let deep_ms = t1.elapsed().as_secs_f64() * 1000.0;
        assert!(!opt_deep.is_empty());

        let rclone_target = RcloneTarget {
            id: "rc-bench".into(),
            name: "RC-Bench".into(),
            enabled: true,
            host: "http://127.0.0.1:5572".into(),
            endpoint: "/vfs/refresh".into(),
            username: String::new(),
            password: String::new(),
            clear_password: false,
            timeout_seconds: 30,
            wait_sync: true,
            regex_mappings: vec![],
            mappings: vec![],
        };
        let mut rclone_hints = Vec::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
        for i in 0..DIR_ANCESTORS {
            rclone_hints.push(RcloneRefreshHint {
                path: format!("/Shows/Show{:04}", i),
                is_dir: true,
                is_deleted: false,
            });
        }
        for i in 0..CHILD_PATHS {
            let path = if i % 2 == 0 {
                let d = i % DIR_ANCESTORS;
                format!("/Shows/Show{:04}/Season 1/E{:04}.mkv", d, i)
            } else {
                format!("/Movies/Movie{:04}/Feature.mkv", i)
            };
            rclone_hints.push(RcloneRefreshHint {
                path,
                is_dir: false,
                is_deleted: false,
            });
        }
        let t2 = Instant::now();
        let planned_rclone =
            IntegrationDispatcher::plan_rclone_refreshes(&[], &rclone_target, &rclone_hints);
        let rclone_ms = t2.elapsed().as_secs_f64() * 1000.0;
        assert!(!planned_rclone.is_empty());

        let tmp = tempfile::TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("bench.db")).unwrap();
        db.upsert_drive(&DriveRecord {
            drive_id: "drv-bench".into(),
            account_id: String::new(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "BenchDrive".into(),
            remark: String::new(),
            is_team_drive: false,
            start_page_token: "tok-1".into(),
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
            last_full_sync_at: None,
            last_inc_sync_at: None,
        })
        .await
        .unwrap();
        let coord = SyncCoordinator::new(
            db,
            GoogleDriveHub::new("", 10.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );
        let mut staged_deleted = Vec::with_capacity(DIR_ANCESTORS + CHILD_PATHS);
        for i in 0..DIR_ANCESTORS {
            staged_deleted.push(StagedChange {
                entry: DriveChangeEntry {
                    file_id: format!("dir-{}", i),
                    removed_or_trashed: true,
                    node: None,
                },
                is_dir: true,
                old_path: Some(format!("/Shows/Show{:04}", i)),
                old_parent_id: "root".into(),
                old_name: format!("Show{:04}", i),
                old_md5: String::new(),
                old_size: 0,
            });
        }
        for i in 0..CHILD_PATHS {
            let old_path = if i % 2 == 0 {
                let d = i % DIR_ANCESTORS;
                format!("/Shows/Show{:04}/Season 1/E{:04}.mkv", d, i)
            } else {
                format!("/Movies/Movie{:04}/Feature.mkv", i)
            };
            staged_deleted.push(StagedChange {
                entry: DriveChangeEntry {
                    file_id: format!("file-{}", i),
                    removed_or_trashed: true,
                    node: None,
                },
                is_dir: false,
                old_path: Some(old_path),
                old_parent_id: "p".into(),
                old_name: format!("E{:04}.mkv", i),
                old_md5: String::new(),
                old_size: 1024,
            });
        }
        let mut overlay = StagedTreeOverlay::default();
        let t3 = Instant::now();
        let res = coord
            .resolve_staged_changes_pass3(
                "drv-bench",
                "tok-1",
                &mut overlay,
                Vec::new(),
                staged_deleted,
                &[],
            )
            .await
            .unwrap()
            .unwrap();
        let pass3_ms = t3.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(res.resolved_changes.len(), DIR_ANCESTORS + CHILD_PATHS / 2);

        println!(
            "BENCH_RESULTS optimize_downstream_events={:.3}ms optimize_deep_refresh_paths={:.3}ms plan_rclone_refreshes={:.3}ms resolve_staged_changes_pass3={:.3}ms",
            events_ms, deep_ms, rclone_ms, pass3_ms
        );
    }

    #[tokio::test]
    async fn test_commit_incremental_batch_cas_preserves_task_edit_and_non_resurrection() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_commit.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            crate::gdrive::GoogleDriveHub::new("", 5.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let acc = GoogleAccount {
            id: "acc-inc-commit".into(),
            name: "Acc".into(),
            email: "inc@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        let drive = DriveRecord {
            drive_id: "drv-inc-commit".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok-1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 0,
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();

        let make_task = |id: &str, name: &str| SyncTask {
            id: id.into(),
            name: name.into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: drive.drive_id.clone(),
            local_mount_root: String::new(),
            strm_output_dir: tmp.path().join("strm-orig").to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 24,
            num_threads: 4,
            meta_download_cap: 4,
            meta_upload_streams: 2,
            meta_upload_cap: 2,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: true,
            protect_subtitles_on_delete: false,
            clean_empty_folders: true,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 200,
            max_delete_ratio: 0.15,
            last_run_at: None,
            last_status: String::new(),
        };

        let mut stale_edited = make_task("task-edited", "Original Name");
        let mut stale_deleted = make_task("task-deleted", "To Be Deleted");
        db.upsert_task(&stale_edited).await.unwrap();
        db.upsert_task(&stale_deleted).await.unwrap();

        // Simulate concurrent user edit on task-edited and deletion of task-deleted before commit
        let mut live_edited = stale_edited.clone();
        live_edited.name = "Concurrently Edited Name".into();
        live_edited.strm_output_dir = tmp.path().join("strm-edited").to_string_lossy().to_string();
        db.upsert_task(&live_edited).await.unwrap();
        db.delete_task(&stale_deleted.id).await.unwrap();

        let run_at = Utc::now();
        stale_edited.last_run_at = Some(run_at);
        stale_edited.last_status = "ManualIncremental: +3 / ~0 / -0 STRM".into();
        stale_deleted.last_run_at = Some(run_at);
        stale_deleted.last_status = "ManualIncremental: +1 / ~0 / -0 STRM".into();

        let mut window = StagedIncrementalWindow {
            drive: drive.clone(),
            acc,
            base_token: "tok-1".into(),
            new_token: "tok-2".into(),
            overlay: StagedTreeOverlay::default(),
            resolved_changes: vec![],
            defer_token_advance: false,
            rclone_hints: vec![],
            alist_refresh_paths: vec![],
            deferred_rclone_alist: false,
        };
        let committed = coord
            .commit_incremental_batch_cas(&drive.drive_id, &mut window, vec![], vec![], vec![])
            .await
            .unwrap();
        assert!(committed);
        coord
            .persist_incremental_task_updates(
                vec![
                    (
                        stale_edited,
                        SyncExecutionStats {
                            task_id: "task-edited".into(),
                            task_name: "Original Name".into(),
                            mode: "ManualIncremental".into(),
                            strm_created: 3,
                            ..Default::default()
                        },
                    ),
                    (
                        stale_deleted,
                        SyncExecutionStats {
                            task_id: "task-deleted".into(),
                            task_name: "To Be Deleted".into(),
                            mode: "ManualIncremental".into(),
                            strm_created: 1,
                            ..Default::default()
                        },
                    ),
                ],
                false,
            )
            .await
            .unwrap();

        let after_edit = db.get_task("task-edited").await.unwrap().unwrap();
        assert_eq!(after_edit.name, "Concurrently Edited Name");
        assert_eq!(after_edit.strm_output_dir, live_edited.strm_output_dir);
        assert_eq!(after_edit.last_run_at, Some(run_at));
        assert_eq!(
            after_edit.last_status,
            "ManualIncremental: +3 / ~0 / -0 STRM"
        );
        assert!(db.get_task("task-deleted").await.unwrap().is_none());

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_deferred_window_upserts_uploaded_meta_nodes_and_skips_deletes_ledger_approvals() {
        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_defer_meta.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            crate::gdrive::GoogleDriveHub::new("", 5.0).unwrap(),
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let acc = GoogleAccount {
            id: "acc-defer".into(),
            name: "Acc".into(),
            email: "defer@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        let drive = DriveRecord {
            drive_id: "drv-defer".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok-1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();
        db.upsert_node(&CloudNode {
            id: "f-keep-until-commit".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            name: "KeepMe.mkv".into(),
            mime_type: "video/x-matroska".into(),
            is_dir: false,
            size: 1024,
            md5_checksum: "md5-keep".into(),
            modified_time: 100,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        })
        .await
        .unwrap();

        let uploaded_node = CloudNode {
            id: "f-uploaded-nfo".into(),
            drive_id: drive.drive_id.clone(),
            parent_id: drive.drive_id.clone(),
            name: "KeepMe.nfo".into(),
            mime_type: "text/xml".into(),
            is_dir: false,
            size: 42,
            md5_checksum: "md5-up".into(),
            modified_time: 200,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        };
        let approval = PendingApprovalBatch {
            id: "appr-defer".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: "task-defer".into(),
            task_name: "DeferTask".into(),
            created_at: Utc::now(),
            reason: "blocked".into(),
            breaker_meta: None,
            delete_strm_paths: vec!["/tmp/KeepMe.strm".into()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        };
        let del_ev = crate::db::IncrementalDeleteEvent {
            task_id: "task-defer".into(),
            net_deletes: 2,
            recorded_at: Utc::now().timestamp(),
            window_secs: 3600,
        };

        let mut overlay = StagedTreeOverlay::default();
        overlay.mark_deleted_file("f-keep-until-commit".into());
        let mut window = StagedIncrementalWindow {
            drive: drive.clone(),
            acc,
            base_token: "tok-1".into(),
            new_token: "tok-2".into(),
            overlay,
            resolved_changes: vec![],
            defer_token_advance: true,
            rclone_hints: vec![],
            alist_refresh_paths: vec![],
            deferred_rclone_alist: false,
        };

        let committed = coord
            .commit_incremental_batch_cas(
                &drive.drive_id,
                &mut window,
                vec![uploaded_node.clone()],
                vec![approval],
                vec![del_ev],
            )
            .await
            .unwrap();
        assert!(committed);

        // Cursor must stay at base_token, existing node must not be deleted, uploaded_meta_nodes
        // and already-executed disk delete_events must be persisted, and approvals must be skipped
        // until commit.
        assert_eq!(
            db.get_drive(&drive.drive_id)
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok-1"
        );
        assert!(db.get_node("f-uploaded-nfo").await.unwrap().is_some());
        assert!(db.get_node("f-keep-until-commit").await.unwrap().is_some());
        assert!(db.list_pending_approvals().await.unwrap().is_empty());
        assert_eq!(
            coord.recent_task_delete_count("task-defer").await.unwrap(),
            2
        );

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_local_strm_write_and_delete_errors_defer_cursor_and_recover_on_retry() {
        use axum::{
            routing::{get, post},
            Json, Router,
        };
        use serde_json::json;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_disk_err.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();

        let strm_dir = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        // Inject a cross-platform local write error by placing a directory at the target STRM path,
        // and a cross-platform local delete error by placing a directory at the deleted STRM path.
        let blocked_create_strm = strm_dir.join("NewMovie.strm");
        let blocked_delete_strm = strm_dir.join("OldMovie.strm");
        std::fs::create_dir_all(&blocked_create_strm).unwrap();
        std::fs::create_dir_all(&blocked_delete_strm).unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/token",
                post(|| async { Json(json!({ "access_token": "tok_disk", "expires_in": 3600 })) }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async {
                    Json(json!({
                        "newStartPageToken": "tok_2",
                        "changes": [
                            { "fileId": "f_old", "removed": true },
                            {
                                "fileId": "f_new",
                                "removed": false,
                                "file": {
                                    "id": "f_new",
                                    "name": "NewMovie.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_disk"],
                                    "size": "1048576",
                                    "md5Checksum": "md5_new",
                                    "modifiedTime": "2026-01-02T00:00:00Z",
                                    "trashed": false
                                }
                            }
                        ]
                    }))
                }),
            );
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_disk".into(),
            name: "DiskAcc".into(),
            email: "disk@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        let drive = DriveRecord {
            drive_id: "drv_disk".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(
            &drive,
            &[CloudNode {
                id: "f_old".into(),
                drive_id: "drv_disk".into(),
                parent_id: "drv_disk".into(),
                name: "OldMovie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1048576,
                md5_checksum: "md5_old".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }],
        )
        .await
        .unwrap();

        let task = SyncTask {
            id: "task_disk".into(),
            name: "DiskTask".into(),
            enabled: true,
            drive_id: "drv_disk".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv_disk".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 24,
            num_threads: 2,
            meta_download_cap: 2,
            meta_upload_streams: 1,
            meta_upload_cap: 1,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 10,
            max_delete_ratio: 0.99,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let gdrive =
            crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url)
                .unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        let coord = SyncCoordinator::new(
            db.clone(),
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        // First attempt hits local delete + STRM write errors: cursor must stay at tok_1.
        let outcome1 = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_disk",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(outcome1.status, IncrementalSyncStatus::Deferred);
        assert_eq!(
            db.get_drive("drv_disk")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_1",
            "local disk error must hold start_page_token at base_token"
        );
        assert!(
            db.get_node("f_old").await.unwrap().is_some(),
            "deferred window must not delete gd_nodes"
        );
        assert!(
            db.get_node("f_new").await.unwrap().is_none(),
            "deferred window must not advance gd_nodes"
        );

        // Resolve disk obstructions: turn OldMovie.strm into a normal file and clear NewMovie.strm.
        std::fs::remove_dir(&blocked_create_strm).unwrap();
        std::fs::remove_dir(&blocked_delete_strm).unwrap();
        std::fs::write(&blocked_delete_strm, "old-link").unwrap();

        // Retry replays tok_1, completes both local delete and STRM create, and commits tok_2.
        let outcome2 = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_disk",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        srv.abort();

        assert_eq!(outcome2.status, IncrementalSyncStatus::Committed);
        assert_eq!(
            db.get_drive("drv_disk")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_2"
        );
        assert!(!blocked_delete_strm.exists());
        assert!(blocked_create_strm.is_file());
        assert!(db.get_node("f_old").await.unwrap().is_none());
        assert!(db.get_node("f_new").await.unwrap().is_some());

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_post_apply_deferral_persists_delete_events_and_suppresses_ghost_approvals() {
        use axum::{
            routing::{get, post},
            Json, Router,
        };
        use serde_json::json;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_post_apply_defer.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();

        // Task 1: deletable OldMovie.strm (succeeds in post-apply -> delete_events) + directory
        // obstruction at NewMovie.strm (deferred STRM create fails in post-apply -> flips
        // defer_token_advance = true after Task 1 already deleted OldMovie.strm).
        let strm_dir_1 = tmp.path().join("strm_1");
        std::fs::create_dir_all(&strm_dir_1).unwrap();
        let old_strm_1 = strm_dir_1.join("OldMovie.strm");
        std::fs::write(&old_strm_1, "old-link").unwrap();
        let blocked_new_strm_1 = strm_dir_1.join("NewMovie.strm");
        std::fs::create_dir_all(&blocked_new_strm_1).unwrap();

        // Task 2: triggers delete circuit breaker in pre-commit; its PendingApprovalBatch is
        // discarded when Task 1 flips defer_token_advance = true post-apply.
        let strm_dir_2 = tmp.path().join("strm_2");
        std::fs::create_dir_all(&strm_dir_2).unwrap();
        let trigger_strm_2 = strm_dir_2.join("OldMovie.strm");
        std::fs::write(&trigger_strm_2, "old-link-2").unwrap();
        for i in 0..5 {
            std::fs::write(strm_dir_2.join(format!("Keep{}.strm", i)), "keep").unwrap();
        }

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let app = Router::new()
            .route(
                "/token",
                post(|| async { Json(json!({ "access_token": "tok_pa", "expires_in": 3600 })) }),
            )
            .route(
                "/drive/v3/changes",
                get(|| async {
                    Json(json!({
                        "newStartPageToken": "tok_2",
                        "changes": [
                            { "fileId": "f_old", "removed": true },
                            {
                                "fileId": "f_new",
                                "removed": false,
                                "file": {
                                    "id": "f_new",
                                    "name": "NewMovie.mkv",
                                    "mimeType": "video/x-matroska",
                                    "parents": ["drv_pa"],
                                    "size": "1048576",
                                    "md5Checksum": "md5_new",
                                    "modifiedTime": "2026-01-02T00:00:00Z",
                                    "trashed": false
                                }
                            }
                        ]
                    }))
                }),
            );
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_pa".into(),
            name: "PaAcc".into(),
            email: "pa@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        let drive = DriveRecord {
            drive_id: "drv_pa".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(
            &drive,
            &[CloudNode {
                id: "f_old".into(),
                drive_id: "drv_pa".into(),
                parent_id: "drv_pa".into(),
                name: "OldMovie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1048576,
                md5_checksum: "md5_old".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }],
        )
        .await
        .unwrap();

        let make_task =
            |id: &str, name: &str, dir: &std::path::Path, cb: bool, max_del: usize| SyncTask {
                id: id.into(),
                name: name.into(),
                enabled: true,
                drive_id: "drv_pa".into(),
                cloud_monitor_path: "/Movies".into(),
                cloud_monitor_folder_id: "drv_pa".into(),
                local_mount_root: String::new(),
                strm_output_dir: dir.to_string_lossy().to_string(),
                folder_mappings: vec![],
                mount_check_group_id: String::new(),
                realtime_webhook_enabled: false,
                poll_interval_seconds: 300,
                full_sync_interval_hours: 24,
                num_threads: 2,
                meta_download_cap: 2,
                meta_upload_streams: 1,
                meta_upload_cap: 1,
                strm_mode: StrmMode::Cloud,
                cloud_link_type: CloudLinkType::Custom,
                cloud_base_url: "https://example.com".into(),
                cloud_url_suffix: String::new(),
                strm_strip_prefix: String::new(),
                strm_exts: ".mkv".into(),
                min_video_size_mb: 0,
                exclude_keywords: String::new(),
                skip_bdmv_fragments: true,
                force_overwrite_strm: false,
                download_missing_meta: false,
                meta_download_source: MetaDownloadSource::DriveApi,
                meta_exts: ".nfo".into(),
                max_meta_size_mb: 100,
                oversized_meta_approval_enabled: true,
                conflict_policy: MetaConflictPolicy::KeepLocal,
                local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
                upload_meta_whitelist: String::new(),
                enable_paired_orphan_gc: false,
                protect_subtitles_on_delete: false,
                clean_empty_folders: false,
                direct_folder_delete_fastpath: true,
                circuit_breaker_enabled: cb,
                max_delete_count: max_del,
                max_delete_ratio: 0.99,
                last_run_at: None,
                last_status: String::new(),
            };
        let task1 = make_task("task_pa_1", "PaTask1", &strm_dir_1, false, 10);
        // Task 2 has only f_old deleted (no net create offset since NewMovie.strm is already on
        // disk), and max_delete_count = 0 so 1 net delete triggers the delete circuit breaker.
        std::fs::write(strm_dir_2.join("NewMovie.strm"), "existing").unwrap();
        let task2 = make_task("task_pa_2", "PaTask2", &strm_dir_2, true, 0);
        db.upsert_task(&task1).await.unwrap();
        db.upsert_task(&task2).await.unwrap();

        let gdrive =
            crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url)
                .unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        let coord = SyncCoordinator::new(
            db.clone(),
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        // Attempt 1: Task 1 deletes OldMovie.strm on disk then fails deferred create of NewMovie.strm
        // in post-apply, flipping defer_token_advance = true.
        let outcome1 = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_pa",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        assert_eq!(outcome1.status, IncrementalSyncStatus::Deferred);
        assert_eq!(
            db.get_drive("drv_pa")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_1"
        );
        assert!(
            !old_strm_1.exists(),
            "Task 1 local delete executed on disk before post-apply error"
        );
        assert_eq!(
            coord.recent_task_delete_count("task_pa_1").await.unwrap(),
            1,
            "real disk delete must be persisted to task_delete_events even on post-apply deferral"
        );
        assert!(
            db.list_pending_approvals().await.unwrap().is_empty(),
            "deferred window must not persist pending_approvals"
        );
        for rep in &outcome1.reports {
            assert!(
                rep.pending_approval_id.is_none(),
                "deferred reports must not expose unpersisted pending_approval_id"
            );
        }
        let history1 = db.list_history(10).await.unwrap();
        assert!(
            history1
                .iter()
                .all(|(_, h)| h.pending_approval_id.is_none()),
            "sync_history must not record ghost pending_approval_id when deferred"
        );
        assert!(
            trigger_strm_2.exists(),
            "Task 2 circuit breaker protected Trigger STRM on disk"
        );

        // Clear the directory obstruction and retry: cursor commits, delete ledger is not
        // double-counted, and Task 2's approval batch is now persisted.
        std::fs::remove_dir(&blocked_new_strm_1).unwrap();
        let outcome2 = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_pa",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        srv.abort();

        assert_eq!(outcome2.status, IncrementalSyncStatus::Committed);
        assert_eq!(
            db.get_drive("drv_pa")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_2"
        );
        assert!(blocked_new_strm_1.is_file());
        assert_eq!(
            coord.recent_task_delete_count("task_pa_1").await.unwrap(),
            1,
            "retry must not double-count already-deleted STRM in task_delete_events"
        );
        let approvals = db.list_pending_approvals().await.unwrap();
        assert_eq!(approvals.len(), 1);
        let task2_rep = outcome2
            .reports
            .iter()
            .find(|r| r.task_id == "task_pa_2")
            .unwrap();
        assert_eq!(
            task2_rep.pending_approval_id.as_deref(),
            Some(approvals[0].id.as_str())
        );

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_post_apply_permanent_error_does_not_defer_cursor() {
        use axum::{
            routing::{get, post},
            Json, Router,
        };
        use serde_json::json;

        let tmp = tempfile::TempDir::new().unwrap();
        let db = crate::db::Database::open(&tmp.path().join("inc_perm_post_apply.db")).unwrap();
        let mut cfg = db.load_config().unwrap();
        cfg.logging.log_save_enabled = false;
        db.save_config(&cfg).await.unwrap();

        let strm_dir = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_dir).unwrap();
        let old_strm = strm_dir.join("OldMovie.strm");
        std::fs::write(&old_strm, "old-link").unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base_url = format!("http://{}", listener.local_addr().unwrap());
        let long_name = format!("{}.mkv", "a".repeat(300));
        let app = Router::new()
            .route(
                "/token",
                post(|| async { Json(json!({ "access_token": "tok_perm", "expires_in": 3600 })) }),
            )
            .route(
                "/drive/v3/changes",
                get(move || {
                    let long_name = long_name.clone();
                    async move {
                        Json(json!({
                            "newStartPageToken": "tok_2",
                            "changes": [
                                { "fileId": "f_old", "removed": true },
                                {
                                    "fileId": "f_too_long",
                                    "removed": false,
                                    "file": {
                                        "id": "f_too_long",
                                        "name": long_name,
                                        "mimeType": "video/x-matroska",
                                        "parents": ["drv_perm"],
                                        "size": "1048576",
                                        "md5Checksum": "md5_long",
                                        "modifiedTime": "2026-01-02T00:00:00Z",
                                        "trashed": false
                                    }
                                }
                            ]
                        }))
                    }
                }),
            );
        let srv = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });

        let acc = GoogleAccount {
            id: "acc_perm".into(),
            name: "PermAcc".into(),
            email: "perm@example.com".into(),
            auth_type: GoogleAuthType::OAuth,
            client_id: "cid".into(),
            client_secret: "csec".into(),
            refresh_token: "rt".into(),
            sa_private_key: String::new(),
            sa_project_id: String::new(),
            sa_token_uri: String::new(),
            oauth_scopes: String::new(),
            qps_limit: None,
            enabled: true,
            read_only_lock: false,
            created_at: Utc::now(),
        };
        let drive = DriveRecord {
            drive_id: "drv_perm".into(),
            account_id: acc.id.clone(),
            watch_account_id: String::new(),
            pool_id: String::new(),
            pull_concurrency_mode: "auto".into(),
            pull_concurrency: 0,
            pull_stream_cap: 0,
            pull_calibrated_at: None,
            drive_name: "Movies".into(),
            remark: String::new(),
            is_team_drive: true,
            start_page_token: "tok_1".into(),
            last_full_sync_at: None,
            last_inc_sync_at: None,
            watch_channel_id: String::new(),
            watch_resource_id: String::new(),
            watch_expiration: None,
            total_nodes: 1,
        };
        db.upsert_account(&acc).await.unwrap();
        db.upsert_drive(&drive).await.unwrap();
        db.replace_drive_tree(
            &drive,
            &[CloudNode {
                id: "f_old".into(),
                drive_id: "drv_perm".into(),
                parent_id: "drv_perm".into(),
                name: "OldMovie.mkv".into(),
                mime_type: "video/x-matroska".into(),
                is_dir: false,
                size: 1048576,
                md5_checksum: "md5_old".into(),
                modified_time: 100,
                shortcut_target_id: String::new(),
                shortcut_target_mime: String::new(),
                trashed: false,
            }],
        )
        .await
        .unwrap();

        let task = SyncTask {
            id: "task_perm".into(),
            name: "PermTask".into(),
            enabled: true,
            drive_id: "drv_perm".into(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: "drv_perm".into(),
            local_mount_root: String::new(),
            strm_output_dir: strm_dir.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: false,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 24,
            num_threads: 2,
            meta_download_cap: 2,
            meta_upload_streams: 1,
            meta_upload_cap: 1,
            strm_mode: StrmMode::Cloud,
            cloud_link_type: CloudLinkType::Custom,
            cloud_base_url: "https://example.com".into(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: false,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::KeepLocal,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: String::new(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: false,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: false,
            max_delete_count: 10,
            max_delete_ratio: 0.99,
            last_run_at: None,
            last_status: String::new(),
        };
        db.upsert_task(&task).await.unwrap();

        let gdrive =
            crate::gdrive::GoogleDriveHub::new_with_base_urls("", 200.0, &base_url, &base_url)
                .unwrap();
        gdrive.set_test_token_uri_override(format!("{}/token", base_url));
        let coord = SyncCoordinator::new(
            db.clone(),
            gdrive,
            crate::integrations::IntegrationDispatcher::new().unwrap(),
        );

        let outcome = coord
            .run_drive_incremental_sync_with_outcome(
                "drv_perm",
                "ManualIncremental",
                false,
                None,
                None,
            )
            .await
            .unwrap();
        srv.abort();

        assert_eq!(
            outcome.status,
            IncrementalSyncStatus::Committed,
            "permanent unsafe relative path error in deferred STRM create must not defer cursor"
        );
        assert_eq!(
            db.get_drive("drv_perm")
                .await
                .unwrap()
                .unwrap()
                .start_page_token,
            "tok_2"
        );
        assert!(!old_strm.exists());
        assert_eq!(outcome.reports.len(), 1);
        assert_eq!(outcome.reports[0].errors.len(), 1);

        coord.shutdown_log_writer().await;
    }
}
