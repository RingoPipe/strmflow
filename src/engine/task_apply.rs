use super::full_sync::{
    PendingMetaDl, StageCloudMetaItemReq, StagedMetaDownloadBatch, StagedMetaDownloadReq,
};
use super::incremental::{PendingBroadcast, PendingTaskDownstream};
use super::locks::StrmDirLockManager;
#[cfg(test)]
use super::overlay::StagedTreeOverlay;
use super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::pool::ResolvedReadPool;
use super::{CircuitBreakerReason, CircuitBreakerScanRequirement, SyncCoordinator};
use crate::job_control::JobControl;
use crate::metadata::*;
use crate::metadata_transfer::{
    MetaUploadItem, MetaUploadOptions, MetaWritePool, MetadataTransferPipeline,
};
use crate::models::*;
use crate::path_utils::norm_slash_path;
use crate::strm::*;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use uuid::Uuid;

struct PendingStrmDelete {
    local_path: PathBuf,
    rel_label: String,
    mapping_strm_root: PathBuf,
    cloud_full_path: String,
}

struct PendingFolderDelete {
    local_path: PathBuf,
    rel_label: String,
    est_strm_count: usize,
    mapping_strm_root: PathBuf,
    cloud_full_path: String,
}

struct PendingMetaDelete {
    local_path: PathBuf,
    rel_label: String,
    error_prefix: &'static str,
    sample_action: Option<String>,
    downstream_event: Option<DownstreamChangeEvent>,
}

struct CreateCandidate {
    node: CloudNode,
    full_cloud_path: String,
    rel_path: String,
    mapping_strm_root: PathBuf,
    scoped_task: SyncTask,
}

enum CandidateEventSlot {
    Ready(DownstreamChangeEvent),
    PendingStrm(usize),
    PendingMeta(usize),
}

struct TaskApplyRules {
    strm_exts: HashSet<String>,
    meta_exts: HashSet<String>,
    upload_exts: HashSet<String>,
    exclude_kws: Vec<String>,
    min_bytes: i64,
}

impl TaskApplyRules {
    fn from_task(task: &SyncTask) -> Self {
        Self {
            strm_exts: parse_ext_set(&task.strm_exts),
            meta_exts: parse_ext_set(&task.meta_exts),
            upload_exts: parse_ext_set(&task.upload_meta_whitelist),
            exclude_kws: parse_keywords(&task.exclude_keywords),
            min_bytes: (task.min_video_size_mb as i64) * 1024 * 1024,
        }
    }
}

#[derive(Default)]
struct TaskApplyPlan {
    pending_strm_deletes: Vec<PendingStrmDelete>,
    pending_folder_deletes: Vec<PendingFolderDelete>,
    pending_meta_deletes: Vec<PendingMetaDelete>,
    create_candidates: Vec<CreateCandidate>,
    created_or_moved_dirs: Vec<(PathBuf, String)>,
    protected_roots: Vec<String>,
    downstream_events: Vec<DownstreamChangeEvent>,
    strm_roots: Vec<PathBuf>,
    extra_broadcasts: Vec<PendingBroadcast>,
}

struct LocalDeleteOutcome {
    folders_fast_deleted: usize,
    strm_deleted: usize,
    meta_deleted_or_gc: usize,
    sample_actions: Vec<String>,
    events: Vec<DownstreamChangeEvent>,
    errors: Vec<String>,
}

struct PrevalidatedStrmCreates {
    verified_planned_creates: usize,
    strm_slot_by_cand: Vec<Option<usize>>,
    validated_strm_paths: Vec<Option<Result<PathBuf>>>,
}

struct TaskApplyEnv<'a> {
    task: &'a SyncTask,
    drive: &'a DriveRecord,
    rules: &'a TaskApplyRules,
    dry_run: bool,
}

pub(super) struct DeferredApprovalTelemetry {
    pub(super) task_id: String,
    pub(super) task_name: String,
    pub(super) max_meta_size_mb: u64,
    pub(super) triggered_cb_log: Option<(CircuitBreakerReason, String)>,
    pub(super) oversized_meta_log: Option<(String, usize, String)>,
    pub(super) silent_ignored_oversized: usize,
}

pub(super) struct TaskLocalApplyOutput {
    pub(super) stats: SyncExecutionStats,
    plan: TaskApplyPlan,
    rules: TaskApplyRules,
    prevalidated_strms: PrevalidatedStrmCreates,
    candidate_events: Vec<CandidateEventSlot>,
    pending_meta_dls: Vec<PendingMetaDl>,
    pending_meta_ups: Vec<MetaUploadItem>,
    pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    staged_meta_downloads: Option<StagedMetaDownloadBatch>,
    deferred_pending_approval: Option<PendingApprovalBatch>,
    triggered_cb_log: Option<(CircuitBreakerReason, String)>,
    oversized_meta_log: Option<(String, usize, String)>,
    strms_applied_pre_commit: bool,
    t0: Instant,
}

pub(super) struct TaskDeferredTransferCtx<'a> {
    pub(super) task: &'a SyncTask,
    pub(super) acc: &'a GoogleAccount,
    pub(super) drive: &'a DriveRecord,
    pub(super) dry_run: bool,
    pub(super) lock_roots: Option<&'a [PathBuf]>,
    pub(super) job_id: Option<&'a str>,
    pub(super) task_ctrl: Option<&'a Arc<JobControl>>,
}

struct TaskClassifyCtx<'a> {
    monitor_prefix: &'a str,
    m_strm_root: &'a Path,
    scoped_task: &'a SyncTask,
    apply_snapshot: &'a IncrementalApplySnapshot,
    rules: &'a TaskApplyRules,
    dry_run: bool,
}

struct LocalDeleteConfig {
    meta_exts: HashSet<String>,
    protect_subs: bool,
    direct_fastpath: bool,
    enable_gc: bool,
    clean_empty: bool,
    dry_run: bool,
}

impl SyncCoordinator {
    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn apply_changes_to_task(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        drive: &DriveRecord,
        changes: &[ResolvedCloudChange],
        overlay: &StagedTreeOverlay,
        cfg: &AppConfig,
        mode_label: &str,
        dry_run: bool,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        let mut cached_read_pool: Option<ResolvedReadPool> = None;
        let overlay = Arc::new(overlay.clone());
        let (stats, pd, maybe_batch, uploaded_nodes) = self
            .apply_changes_to_task_with_pool(
                task,
                acc,
                drive,
                changes,
                &overlay,
                cfg,
                mode_label,
                dry_run,
                &mut cached_read_pool,
            )
            .await?;
        if maybe_batch.is_some() || !uploaded_nodes.is_empty() {
            self.db
                .run_blocking_write(move |db| {
                    if let Some(batch) = maybe_batch {
                        db.save_pending_approval(&batch)?;
                    }
                    for up_node in uploaded_nodes {
                        let _ = db.upsert_node(&up_node);
                    }
                    Ok(())
                })
                .await?;
        }
        Ok((stats, pd))
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn apply_changes_to_task_with_pool(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        drive: &DriveRecord,
        changes: &[ResolvedCloudChange],
        overlay: &Arc<StagedTreeOverlay>,
        cfg: &AppConfig,
        mode_label: &str,
        dry_run: bool,
        cached_read_pool: &mut Option<ResolvedReadPool>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let drive_id_owned = drive.drive_id.clone();
        let changes_owned = changes.to_vec();
        let overlay_owned = Arc::clone(overlay);
        let apply_snapshot = self
            .db
            .run_blocking(move |bdb| {
                Ok(Self::build_incremental_apply_snapshot(
                    &bdb,
                    &drive_id_owned,
                    &changes_owned,
                    &overlay_owned,
                ))
            })
            .await?;
        self.apply_changes_to_task_with_pool_snapshot(
            task,
            acc,
            drive,
            changes,
            &apply_snapshot,
            cfg,
            mode_label,
            dry_run,
            cached_read_pool,
            None,
            None,
        )
        .await
    }

    #[cfg(test)]
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn apply_changes_to_task_with_pool_snapshot(
        &self,
        task: &SyncTask,
        acc: &GoogleAccount,
        drive: &DriveRecord,
        changes: &[ResolvedCloudChange],
        apply_snapshot: &IncrementalApplySnapshot,
        cfg: &AppConfig,
        mode_label: &str,
        dry_run: bool,
        cached_read_pool: &mut Option<ResolvedReadPool>,
        job_id: Option<&str>,
        task_ctrl: Option<&Arc<JobControl>>,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        Option<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let planned = self
            .plan_task_local_changes_snapshot(
                task,
                drive,
                changes,
                apply_snapshot,
                mode_label,
                dry_run,
            )
            .await?;
        let (prepared, approval_batches, uploaded_nodes) = self
            .run_task_pre_commit_transfers(
                TaskDeferredTransferCtx {
                    task,
                    acc,
                    drive,
                    dry_run,
                    lock_roots: None,
                    job_id,
                    task_ctrl,
                },
                planned,
                cached_read_pool,
            )
            .await?;
        let (stats, pending_downstream, actual_net_deletes, approval_telemetry) = self
            .apply_committed_task_local_changes(task, drive, cfg, dry_run, false, prepared)
            .await?;
        if let Some(telemetry) = approval_telemetry {
            self.emit_deferred_approval_telemetry(&[telemetry]);
        }
        if !dry_run && actual_net_deletes > 0 {
            self.record_task_deletes(&task.id, actual_net_deletes)
                .await?;
        }
        Ok((
            stats,
            pending_downstream,
            approval_batches.into_iter().next(),
            uploaded_nodes,
        ))
    }

    /// Pre-commit planning and guard phase (run under per-task `strm_dir_locks`):
    /// classifies changes, pre-validates eligible STRM create targets, evaluates the delete
    /// circuit breaker against SQLite history, and stages metadata transfers without mutating
    /// local STRM files or recording delete-ledger entries.
    pub(super) async fn plan_task_local_changes_snapshot(
        &self,
        task: &SyncTask,
        drive: &DriveRecord,
        changes: &[ResolvedCloudChange],
        apply_snapshot: &IncrementalApplySnapshot,
        mode_label: &str,
        dry_run: bool,
    ) -> Result<TaskLocalApplyOutput> {
        let t0 = Instant::now();
        let mut stats = SyncExecutionStats {
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            mode: mode_label.to_string(),
            dry_run,
            ..Default::default()
        };

        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let rules = TaskApplyRules::from_task(task);
        let env = TaskApplyEnv {
            task,
            drive,
            rules: &rules,
            dry_run,
        };
        let mut plan = TaskApplyPlan::default();

        for mapping in &task.effective_mappings() {
            Self::classify_mapping_changes(
                &env,
                mapping,
                &base_strm_root,
                changes,
                apply_snapshot,
                &mut stats,
                &mut plan,
            )
            .await?;
        }

        let mut prevalidated_strms = Self::prevalidate_strm_create_candidates(
            &plan.create_candidates,
            &rules,
            &plan.pending_strm_deletes,
            &plan.pending_folder_deletes,
        )
        .await?;
        let (deferred_pending_approval, triggered_cb_log) = self
            .evaluate_planned_deletes_circuit_breaker(
                task,
                dry_run,
                prevalidated_strms.verified_planned_creates,
                &mut stats,
                &mut plan,
            )
            .await?;
        if !dry_run && !stats.circuit_breaker_triggered {
            Self::probe_pending_file_deletes(&mut plan, &mut stats).await?;
        }

        let (mut candidate_events, mut pending_meta_dls, pending_meta_ups, pending_oversized_meta) =
            Self::stage_create_candidates(
                &env,
                &mut stats,
                &plan,
                &prevalidated_strms.strm_slot_by_cand,
            )
            .await?;

        let has_local_deletes = !plan.pending_folder_deletes.is_empty()
            || !plan.pending_strm_deletes.is_empty()
            || !plan.pending_meta_deletes.is_empty();
        let strms_applied_pre_commit = if !has_local_deletes {
            let strm_events = Self::execute_strm_create_candidates(
                dry_run,
                &mut stats,
                &mut plan,
                std::mem::replace(
                    &mut prevalidated_strms,
                    PrevalidatedStrmCreates {
                        verified_planned_creates: 0,
                        strm_slot_by_cand: Vec::new(),
                        validated_strm_paths: Vec::new(),
                    },
                ),
            )
            .await?;
            Self::resolve_strm_candidate_slots(&mut candidate_events, strm_events);
            true
        } else {
            false
        };

        if !dry_run && !pending_meta_dls.is_empty() {
            Self::snapshot_pending_meta_dl_parents(&mut pending_meta_dls).await?;
        }

        Ok(TaskLocalApplyOutput {
            stats,
            plan,
            rules,
            prevalidated_strms,
            candidate_events,
            pending_meta_dls,
            pending_meta_ups,
            pending_oversized_meta,
            staged_meta_downloads: None,
            deferred_pending_approval,
            triggered_cb_log,
            oversized_meta_log: None,
            strms_applied_pre_commit,
            t0,
        })
    }

    /// Pre-commit deferred metadata transfers (run OUTSIDE `strm_dir_locks`):
    /// downloads metadata into a temp staging directory and uploads queued metadata before CAS
    /// commit without mutating final local target paths or SQLite `pending_approvals`.
    pub(super) async fn run_task_pre_commit_transfers(
        &self,
        ctx: TaskDeferredTransferCtx<'_>,
        mut local_out: TaskLocalApplyOutput,
        cached_read_pool: &mut Option<ResolvedReadPool>,
    ) -> Result<(
        TaskLocalApplyOutput,
        Vec<PendingApprovalBatch>,
        Vec<CloudNode>,
    )> {
        let pending_meta_dls = std::mem::take(&mut local_out.pending_meta_dls);
        local_out.staged_meta_downloads = self
            .stage_pending_meta_downloads(
                &ctx,
                pending_meta_dls,
                cached_read_pool,
                &mut local_out.stats,
            )
            .await?;

        let pending_meta_ups = std::mem::take(&mut local_out.pending_meta_ups);
        let deferred_uploaded_nodes = self
            .flush_pending_meta_uploads(&ctx, pending_meta_ups, &mut local_out.stats)
            .await?;

        let mut approval_batches = Vec::new();
        if let Some(cb_batch) = local_out.deferred_pending_approval.take() {
            approval_batches.push(cb_batch);
        }

        let pending_oversized_meta = std::mem::take(&mut local_out.pending_oversized_meta);
        if let Some(oversized_batch) = self
            .build_oversized_meta_approval_batch(ctx.task, pending_oversized_meta, ctx.dry_run)
            .await
        {
            if local_out.stats.pending_approval_id.is_none() {
                local_out.stats.pending_approval_id = Some(oversized_batch.id.clone());
            }
            local_out.oversized_meta_log = Some((
                oversized_batch.id.clone(),
                oversized_batch.oversized_meta_items.len(),
                oversized_batch.reason.clone(),
            ));
            approval_batches.push(oversized_batch);
        }

        Ok((local_out, approval_batches, deferred_uploaded_nodes))
    }

    pub(super) fn emit_deferred_approval_telemetry(&self, items: &[DeferredApprovalTelemetry]) {
        for item in items {
            if let Some((reason, ref msg)) = item.triggered_cb_log {
                crate::metrics::record_circuit_breaker_trigger("incremental", reason.as_str());
                self.emit_log("WARN", "DeleteGuard", msg);
            }
            if let Some((ref batch_id, item_count, ref msg)) = item.oversized_meta_log {
                crate::metrics::record_oversized_meta_action("enqueued");
                tracing::warn!(
                    task_id = %item.task_id,
                    batch_id = %batch_id,
                    item_count,
                    limit_mb = item.max_meta_size_mb,
                    "Enqueued oversized metadata approval batch"
                );
                self.emit_log("WARN", "OversizedMetaGuard", msg);
            } else if item.silent_ignored_oversized > 0 {
                crate::metrics::record_oversized_meta_action("silent_ignored");
                tracing::info!(
                    task_id = %item.task_id,
                    skipped = item.silent_ignored_oversized,
                    limit_mb = item.max_meta_size_mb,
                    "Silently ignored oversized metadata files because approval reminders are disabled"
                );
                self.emit_log(
                    "INFO",
                    "OversizedMetaGuard",
                    format!(
                        "任务 '{}' 跳过了 {} 个超过 {} MB 上限的元数据文件（已关闭待办提醒，自动静默忽略）",
                        item.task_name, item.silent_ignored_oversized, item.max_meta_size_mb
                    ),
                );
            }
        }
    }

    /// Local filesystem apply phase (run under per-task `strm_dir_locks` before atomic CAS
    /// commit): executes local deletes (unless `skip_local_deletes` is set on a deferred window),
    /// then deferred STRM creates, then moves staged metadata downloads into place, and returns
    /// actual net STRM deletes plus deferred approval telemetry so the caller only emits approval
    /// logs/metrics after SQLite actually persists `pending_approvals`.
    pub(super) async fn apply_committed_task_local_changes(
        &self,
        task: &SyncTask,
        drive: &DriveRecord,
        cfg: &AppConfig,
        dry_run: bool,
        skip_local_deletes: bool,
        mut local_out: TaskLocalApplyOutput,
    ) -> Result<(
        SyncExecutionStats,
        Option<PendingTaskDownstream>,
        usize,
        Option<DeferredApprovalTelemetry>,
    )> {
        let approval_telemetry = if !dry_run && !skip_local_deletes {
            let triggered_cb_log = local_out.triggered_cb_log.take();
            let oversized_meta_log = local_out.oversized_meta_log.take();
            let silent_ignored_oversized = if oversized_meta_log.is_none()
                && local_out.stats.meta_oversize_skipped > 0
                && !task.oversized_meta_approval_enabled
            {
                local_out.stats.meta_oversize_skipped
            } else {
                0
            };
            if triggered_cb_log.is_some()
                || oversized_meta_log.is_some()
                || silent_ignored_oversized > 0
            {
                Some(DeferredApprovalTelemetry {
                    task_id: task.id.clone(),
                    task_name: task.name.clone(),
                    max_meta_size_mb: task.max_meta_size_mb,
                    triggered_cb_log,
                    oversized_meta_log,
                    silent_ignored_oversized,
                })
            } else {
                None
            }
        } else {
            local_out.triggered_cb_log.take();
            local_out.oversized_meta_log.take();
            None
        };

        if !skip_local_deletes || local_out.strms_applied_pre_commit {
            if let Some(ref mut staged_batch) = local_out.staged_meta_downloads {
                staged_batch.prune_concurrently_deleted_parents().await?;
            }
        }

        let has_local_deletes = !local_out.plan.pending_folder_deletes.is_empty()
            || !local_out.plan.pending_strm_deletes.is_empty()
            || !local_out.plan.pending_meta_deletes.is_empty();
        if !skip_local_deletes && has_local_deletes {
            let del_res = Self::run_blocking_local_deletes(
                std::mem::take(&mut local_out.plan.pending_folder_deletes),
                std::mem::take(&mut local_out.plan.pending_strm_deletes),
                std::mem::take(&mut local_out.plan.pending_meta_deletes),
                LocalDeleteConfig {
                    meta_exts: local_out.rules.meta_exts.clone(),
                    protect_subs: task.protect_subtitles_on_delete,
                    direct_fastpath: task.direct_folder_delete_fastpath,
                    enable_gc: task.enable_paired_orphan_gc,
                    clean_empty: task.clean_empty_folders,
                    dry_run,
                },
            )
            .await?;

            local_out.stats.folders_fast_deleted += del_res.folders_fast_deleted;
            local_out.stats.strm_deleted += del_res.strm_deleted;
            local_out.stats.meta_deleted_or_gc += del_res.meta_deleted_or_gc;
            let sample_room =
                super::MAX_SAMPLE_ACTIONS.saturating_sub(local_out.stats.sample_actions.len());
            local_out
                .stats
                .sample_actions
                .extend(del_res.sample_actions.into_iter().take(sample_room));
            local_out.stats.errors.extend(del_res.errors);
            local_out.plan.downstream_events.extend(del_res.events);
        }

        if !skip_local_deletes && !local_out.strms_applied_pre_commit {
            let strm_events = Self::execute_strm_create_candidates(
                dry_run,
                &mut local_out.stats,
                &mut local_out.plan,
                local_out.prevalidated_strms,
            )
            .await?;
            Self::resolve_strm_candidate_slots(&mut local_out.candidate_events, strm_events);
        }

        if let Some(mut staged_batch) = local_out.staged_meta_downloads.take() {
            if skip_local_deletes && !local_out.strms_applied_pre_commit {
                staged_batch.cleanup_async().await;
            } else {
                let dl_outcome = Self::commit_staged_meta_downloads(staged_batch, None).await;
                local_out.stats.meta_downloaded += dl_outcome.downloaded;
                local_out.stats.errors.extend(dl_outcome.errors);
                Self::resolve_meta_candidate_slots(
                    &mut local_out.candidate_events,
                    dl_outcome.events,
                );
            }
        }

        for slot in local_out.candidate_events {
            if let CandidateEventSlot::Ready(ev) = slot {
                local_out.plan.downstream_events.push(ev);
            }
        }

        let actual_net_deletes =
            if !dry_run && !skip_local_deletes && !local_out.stats.circuit_breaker_triggered {
                local_out
                    .stats
                    .strm_deleted
                    .saturating_sub(local_out.stats.strm_created)
            } else {
                0
            };

        Self::append_created_or_moved_dir_events(&mut local_out.plan).await?;
        local_out.stats.duration_ms = local_out.t0.elapsed().as_millis();

        let pending_downstream = self
            .build_task_apply_downstream(
                task,
                drive,
                cfg,
                dry_run,
                &local_out.stats,
                local_out.plan,
            )
            .await;

        Ok((
            local_out.stats,
            pending_downstream,
            actual_net_deletes,
            approval_telemetry,
        ))
    }

    async fn classify_mapping_changes(
        env: &TaskApplyEnv<'_>,
        mapping: &TaskFolderMapping,
        base_strm_root: &Path,
        changes: &[ResolvedCloudChange],
        apply_snapshot: &IncrementalApplySnapshot,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let monitor_prefix =
            Self::normalize_monitor_prefix(&env.drive.drive_name, &mapping.cloud_path);
        let m_strm_root =
            Self::resolve_mapping_strm_root_async(base_strm_root, &mapping.strm_sub_dir).await;
        plan.protected_roots
            .push(norm_slash_path(&m_strm_root.to_string_lossy()));
        plan.protected_roots.push(norm_slash_path(&monitor_prefix));
        plan.strm_roots.push(m_strm_root.clone());

        let mut scoped_task = env.task.clone();
        scoped_task.local_mount_root =
            Self::resolve_mapping_mount_root(env.task, &env.drive.drive_name, mapping);

        let ctx = TaskClassifyCtx {
            monitor_prefix: &monitor_prefix,
            m_strm_root: &m_strm_root,
            scoped_task: &scoped_task,
            apply_snapshot,
            rules: env.rules,
            dry_run: env.dry_run,
        };

        for ch in changes {
            let old_rel = ch
                .old_path
                .as_deref()
                .and_then(|p| Self::strip_monitor_scope(p, &monitor_prefix));
            let new_rel = ch
                .new_path
                .as_deref()
                .and_then(|p| Self::strip_monitor_scope(p, &monitor_prefix));

            match (old_rel, new_rel) {
                (None, None) => continue,
                (None, Some(n_rel)) => {
                    Self::classify_added_change(ch, n_rel, &ctx, stats, plan).await;
                }
                (Some(o_rel), None) => {
                    Self::classify_removed_change(ch, o_rel, &ctx, stats, plan).await?;
                }
                (Some(o_rel), Some(n_rel)) => {
                    Self::classify_modified_change(ch, o_rel, n_rel, &ctx, stats, plan).await?;
                }
            }
        }
        Ok(())
    }

    async fn classify_added_change(
        ch: &ResolvedCloudChange,
        n_rel: String,
        ctx: &TaskClassifyCtx<'_>,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) {
        if !ch.is_dir {
            if let Some(ref node) = ch.new_node {
                plan.create_candidates.push(CreateCandidate {
                    node: node.clone(),
                    full_cloud_path: ch.new_path.clone().unwrap_or_default(),
                    rel_path: n_rel,
                    mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                    scoped_task: ctx.scoped_task.clone(),
                });
            }
            return;
        }

        if !n_rel.is_empty() {
            Self::record_created_or_moved_dir(
                ctx.m_strm_root,
                &n_rel,
                ctx.monitor_prefix,
                "Skipping unsafe new directory path in incremental sync",
                stats,
                plan,
            )
            .await;
        }
        Self::enqueue_dir_subtree_candidates(
            &ch.file_id,
            &n_rel,
            ctx.monitor_prefix,
            ctx.m_strm_root,
            ctx.scoped_task,
            ctx.apply_snapshot,
            plan,
        );
    }

    async fn classify_removed_change(
        ch: &ResolvedCloudChange,
        o_rel: String,
        ctx: &TaskClassifyCtx<'_>,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        if Self::has_surviving_sibling(ch, ctx.apply_snapshot) {
            stats.duplicate_siblings_spared += 1;
            if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                stats
                    .sample_actions
                    .push(format!("[同名保护] 忽略删除 '{}'", o_rel));
            }
            return Ok(());
        }

        let cloud_fp = format!("{}/{}", ctx.monitor_prefix.trim_end_matches('/'), o_rel);
        if ch.is_dir {
            Self::enqueue_folder_delete_if_exists(
                ctx.m_strm_root,
                o_rel,
                cloud_fp,
                "Skipping unsafe folder delete path in incremental sync",
                "统计待删目录 STRM 数量任务异常",
                stats,
                plan,
            )
            .await?;
            return Ok(());
        }

        let ext = file_ext_lower(&ch.old_name);
        if ctx.rules.strm_exts.contains(&ext) {
            match target_strm_file_path_async(ctx.m_strm_root.to_path_buf(), o_rel.clone()).await {
                Ok(sp) => {
                    if Self::path_exists_or_inaccessible(&sp).await {
                        plan.pending_strm_deletes.push(PendingStrmDelete {
                            local_path: sp,
                            rel_label: o_rel,
                            mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                            cloud_full_path: cloud_fp,
                        });
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe STRM delete path in incremental sync"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                }
            }
        } else if ctx.rules.meta_exts.contains(&ext) {
            let local_meta =
                match Self::join_rel_async(ctx.m_strm_root.to_path_buf(), o_rel.clone()).await {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(
                            rel = %o_rel,
                            error = %e,
                            "Skipping unsafe metadata delete path in incremental sync"
                        );
                        stats.errors.push(format!("{}: {}", o_rel, e));
                        return Ok(());
                    }
                };
            let local_meta_exists = tokio::fs::try_exists(&local_meta).await.unwrap_or(false);
            let dec = evaluate_alive_metadata(
                ctx.scoped_task,
                AliveMetaInput {
                    cloud_exists: false,
                    local_exists: local_meta_exists,
                    same_content: false,
                    cloud_mtime: 0,
                    local_mtime: 0,
                    cloud_explicitly_deleted_event: true,
                    allowed_for_upload: false,
                },
            );
            if dec == AliveMetaDecision::DeleteLocal && local_meta_exists {
                let local_path_str = local_meta.to_string_lossy().to_string();
                plan.pending_meta_deletes.push(PendingMetaDelete {
                    local_path: local_meta,
                    rel_label: o_rel.clone(),
                    error_prefix: "删除本地元数据失败",
                    sample_action: Some(format!("[-元数据] {}", o_rel)),
                    downstream_event: Some(DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "metadata".into(),
                        is_dir: false,
                        cloud_rel_path: ch.old_path.clone().unwrap_or_default(),
                        local_path: local_path_str,
                        file_size: 0,
                    }),
                });
            }
        }
        Ok(())
    }

    async fn classify_modified_change(
        ch: &ResolvedCloudChange,
        o_rel: String,
        n_rel: String,
        ctx: &TaskClassifyCtx<'_>,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        if o_rel != n_rel {
            return Self::classify_moved_or_renamed_change(ch, o_rel, n_rel, ctx, stats, plan)
                .await;
        }
        if ch.is_dir {
            return Ok(());
        }
        let Some(ref node) = ch.new_node else {
            return Ok(());
        };

        let ext = file_ext_lower(&node.name);
        if ctx.rules.strm_exts.contains(&ext)
            && ((node.md5_checksum != ch.old_md5 && !node.md5_checksum.is_empty())
                || node.size != ch.old_size)
        {
            Self::refresh_wash_upgrade_strm(
                ch,
                node,
                &n_rel,
                ctx.m_strm_root,
                ctx.dry_run,
                stats,
                plan,
            )
            .await?;
        } else if ctx.rules.meta_exts.contains(&ext) {
            // Fast-skip pure permission/attribute touches on metadata files when
            // local file already exists and cloud md5/size did not change, avoiding
            // needless local disk MD5 hashing during permission storms.
            let local_meta =
                match Self::join_rel_async(ctx.m_strm_root.to_path_buf(), n_rel.clone()).await {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(
                            rel = %n_rel,
                            error = %e,
                            "Skipping unsafe metadata path in incremental sync"
                        );
                        stats.errors.push(format!("{}: {}", n_rel, e));
                        return Ok(());
                    }
                };
            let cloud_unchanged = !node.md5_checksum.is_empty()
                && node.md5_checksum == ch.old_md5
                && node.size == ch.old_size;
            let local_exists = if cloud_unchanged {
                tokio::fs::try_exists(&local_meta).await.unwrap_or(false)
            } else {
                false
            };
            if !(local_exists && cloud_unchanged) {
                plan.create_candidates.push(CreateCandidate {
                    node: node.clone(),
                    full_cloud_path: ch.new_path.clone().unwrap_or_default(),
                    rel_path: n_rel,
                    mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                    scoped_task: ctx.scoped_task.clone(),
                });
            }
        }
        Ok(())
    }

    async fn classify_moved_or_renamed_change(
        ch: &ResolvedCloudChange,
        o_rel: String,
        n_rel: String,
        ctx: &TaskClassifyCtx<'_>,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let cloud_fp = format!("{}/{}", ctx.monitor_prefix.trim_end_matches('/'), o_rel);
        if ch.is_dir {
            // Surviving-sibling protection on directory rename/move: preserve the old local
            // folder if another live cloud sibling still occupies `(old_parent_id, old_name)`.
            if Self::has_surviving_sibling(ch, ctx.apply_snapshot) {
                stats.duplicate_siblings_spared += 1;
                if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                    stats
                        .sample_actions
                        .push(format!("[同名保护] 改名/移走保留旧目录 '{}'", o_rel));
                }
            } else {
                Self::enqueue_folder_delete_if_exists(
                    ctx.m_strm_root,
                    o_rel,
                    cloud_fp,
                    "Skipping unsafe old folder delete path on move/rename",
                    "统计迁移旧目录 STRM 数量任务异常",
                    stats,
                    plan,
                )
                .await?;
            }
            if !n_rel.is_empty() {
                Self::record_created_or_moved_dir(
                    ctx.m_strm_root,
                    &n_rel,
                    ctx.monitor_prefix,
                    "Skipping unsafe new folder path on move/rename",
                    stats,
                    plan,
                )
                .await;
            }
            Self::enqueue_dir_subtree_candidates(
                &ch.file_id,
                &n_rel,
                ctx.monitor_prefix,
                ctx.m_strm_root,
                ctx.scoped_task,
                ctx.apply_snapshot,
                plan,
            );
            return Ok(());
        }

        // Surviving-sibling protection on rename/move: do NOT delete the old local
        // STRM/meta if another live cloud duplicate still occupies `(old_parent_id, old_name)`.
        if Self::has_surviving_sibling(ch, ctx.apply_snapshot) {
            stats.duplicate_siblings_spared += 1;
            if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                stats
                    .sample_actions
                    .push(format!("[同名保护] 改名/移走保留旧位 '{}'", o_rel));
            }
        } else {
            Self::handle_moved_file_old_location(ch, o_rel, cloud_fp, ctx, stats, plan).await?;
        }
        if let Some(ref node) = ch.new_node {
            plan.create_candidates.push(CreateCandidate {
                node: node.clone(),
                full_cloud_path: ch.new_path.clone().unwrap_or_default(),
                rel_path: n_rel,
                mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                scoped_task: ctx.scoped_task.clone(),
            });
        }
        Ok(())
    }

    async fn handle_moved_file_old_location(
        ch: &ResolvedCloudChange,
        o_rel: String,
        cloud_fp: String,
        ctx: &TaskClassifyCtx<'_>,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let old_ext = file_ext_lower(&ch.old_name);
        if ctx.rules.strm_exts.contains(&old_ext) {
            match target_strm_file_path_async(ctx.m_strm_root.to_path_buf(), o_rel.clone()).await {
                Ok(sp) => {
                    if Self::path_exists_or_inaccessible(&sp).await {
                        plan.pending_strm_deletes.push(PendingStrmDelete {
                            local_path: sp,
                            rel_label: o_rel,
                            mapping_strm_root: ctx.m_strm_root.to_path_buf(),
                            cloud_full_path: cloud_fp,
                        });
                    }
                }
                Err(e) => {
                    tracing::warn!(
                        rel = %o_rel,
                        error = %e,
                        "Skipping unsafe old STRM delete path on move/rename"
                    );
                    stats.errors.push(format!("{}: {}", o_rel, e));
                }
            }
        } else if ctx.rules.meta_exts.contains(&old_ext) {
            let old_meta =
                match Self::join_rel_async(ctx.m_strm_root.to_path_buf(), o_rel.clone()).await {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(
                            rel = %o_rel,
                            error = %e,
                            "Skipping unsafe old metadata delete path on move/rename"
                        );
                        stats.errors.push(format!("{}: {}", o_rel, e));
                        return Ok(());
                    }
                };
            if tokio::fs::try_exists(&old_meta).await.unwrap_or(false) {
                plan.pending_meta_deletes.push(PendingMetaDelete {
                    local_path: old_meta,
                    rel_label: o_rel,
                    error_prefix: "清理迁移旧元数据失败",
                    sample_action: None,
                    downstream_event: None,
                });
            }
        }
        Ok(())
    }

    async fn refresh_wash_upgrade_strm(
        ch: &ResolvedCloudChange,
        node: &CloudNode,
        n_rel: &str,
        m_strm_root: &Path,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let sp =
            match target_strm_file_path_async(m_strm_root.to_path_buf(), n_rel.to_string()).await {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %n_rel,
                        error = %e,
                        "Skipping unsafe wash-upgrade STRM path"
                    );
                    stats.errors.push(format!("{}: {}", n_rel, e));
                    return Ok(());
                }
            };
        let sp_bg = sp.clone();
        let (refreshed, remove_errors) = tokio::task::spawn_blocking(move || {
            let mut remove_errors = Vec::new();
            if !sp_bg.exists() {
                return (false, remove_errors);
            }
            if dry_run {
                return (true, remove_errors);
            }
            if let Ok(c) = std::fs::read(&sp_bg) {
                if let Err(err) = crate::path_utils::atomic_write_file(&sp_bg, &c) {
                    tracing::warn!(
                        path = %sp_bg.display(),
                        error = %err,
                        "Failed to atomically refresh wash-upgrade STRM file"
                    );
                }
            }
            let (Some(pdir), Some(stem)) =
                (sp_bg.parent(), sp_bg.file_stem().and_then(|s| s.to_str()))
            else {
                return (true, remove_errors);
            };
            if let Ok(rd) = std::fs::read_dir(pdir) {
                for e in rd.flatten() {
                    let fnm = e.file_name().to_string_lossy().to_string();
                    if is_paired_to_stem(&fnm, stem) && is_stream_tech_cache(&fnm) {
                        match std::fs::remove_file(e.path()) {
                            Ok(()) => {}
                            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
                            Err(err) => {
                                remove_errors
                                    .push(format!("清理洗版缓存文件失败 {}: {}", fnm, err));
                            }
                        }
                    }
                }
            }
            (true, remove_errors)
        })
        .await
        .map_err(|e| anyhow!("洗版刷新本地 STRM 任务异常: {}", e))?;

        stats.errors.extend(remove_errors);

        if refreshed {
            stats.wash_upgrades_refreshed += 1;
            if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                stats.sample_actions.push(format!("[洗版刷新] {}", n_rel));
            }
            plan.downstream_events.push(DownstreamChangeEvent {
                action: "wash_upgrade".into(),
                media_kind: "strm".into(),
                is_dir: false,
                cloud_rel_path: ch.new_path.clone().unwrap_or_default(),
                local_path: sp.to_string_lossy().to_string(),
                file_size: node.size,
            });
        }
        Ok(())
    }

    fn has_surviving_sibling(
        ch: &ResolvedCloudChange,
        apply_snapshot: &IncrementalApplySnapshot,
    ) -> bool {
        !ch.old_parent_id.is_empty()
            && !ch.old_name.is_empty()
            && apply_snapshot
                .surviving_siblings
                .get(&(
                    ch.old_parent_id.clone(),
                    ch.old_name.clone(),
                    ch.file_id.clone(),
                ))
                .copied()
                .unwrap_or(false)
    }

    async fn record_created_or_moved_dir(
        m_strm_root: &Path,
        n_rel: &str,
        monitor_prefix: &str,
        warn_msg: &str,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) {
        match Self::join_rel_async(m_strm_root.to_path_buf(), n_rel.to_string()).await {
            Ok(new_local_dir) => {
                let new_cloud_dir = format!("{}/{}", monitor_prefix.trim_end_matches('/'), n_rel);
                plan.created_or_moved_dirs
                    .push((new_local_dir, new_cloud_dir));
            }
            Err(e) => {
                tracing::warn!(rel = %n_rel, error = %e, "{}", warn_msg);
                stats.errors.push(format!("{}: {}", n_rel, e));
            }
        }
    }

    fn enqueue_dir_subtree_candidates(
        file_id: &str,
        n_rel: &str,
        monitor_prefix: &str,
        m_strm_root: &Path,
        scoped_task: &SyncTask,
        apply_snapshot: &IncrementalApplySnapshot,
        plan: &mut TaskApplyPlan,
    ) {
        let Some(descendants) = apply_snapshot.dir_subtrees.get(file_id) else {
            return;
        };
        for (d_node, sub_rel) in descendants {
            if d_node.is_dir {
                continue;
            }
            let combined_rel = if n_rel.is_empty() {
                sub_rel.clone()
            } else {
                format!("{}/{}", n_rel.trim_end_matches('/'), sub_rel)
            };
            let full_cp = format!("{}/{}", monitor_prefix.trim_end_matches('/'), combined_rel);
            plan.create_candidates.push(CreateCandidate {
                node: d_node.clone(),
                full_cloud_path: full_cp,
                rel_path: combined_rel,
                mapping_strm_root: m_strm_root.to_path_buf(),
                scoped_task: scoped_task.clone(),
            });
        }
    }

    async fn enqueue_folder_delete_if_exists(
        m_strm_root: &Path,
        o_rel: String,
        cloud_fp: String,
        warn_msg: &str,
        err_prefix: &str,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<()> {
        let root_bg = m_strm_root.to_path_buf();
        let rel_bg = o_rel.clone();
        let folder_probe = tokio::task::spawn_blocking(move || {
            let local_folder = Self::join_rel(&root_bg, &rel_bg)?;
            let est_opt = if local_folder.exists() {
                Some(count_surviving_main_strms(&local_folder))
            } else {
                None
            };
            Ok::<_, anyhow::Error>((local_folder, est_opt))
        })
        .await
        .map_err(|e| anyhow!("{}: {}", err_prefix, e))?;

        match folder_probe {
            Ok((local_folder, Some(est_strms))) => {
                plan.pending_folder_deletes.push(PendingFolderDelete {
                    local_path: local_folder,
                    rel_label: o_rel,
                    est_strm_count: est_strms,
                    mapping_strm_root: m_strm_root.to_path_buf(),
                    cloud_full_path: cloud_fp,
                });
            }
            Ok((_, None)) => {}
            Err(e) => {
                tracing::warn!(rel = %o_rel, error = %e, "{}", warn_msg);
                stats.errors.push(format!("{}: {}", o_rel, e));
            }
        }
        Ok(())
    }

    pub(super) fn dedupe_and_prune_strm_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
        let mut keyed: Vec<(String, PathBuf)> = roots
            .into_iter()
            .filter_map(|root| {
                let key = Self::normalize_strm_dir_key(&root);
                if key.is_empty() {
                    None
                } else {
                    Some((key, root))
                }
            })
            .collect();
        keyed.sort_by(|a, b| a.0.len().cmp(&b.0.len()).then_with(|| a.0.cmp(&b.0)));

        let mut kept_keys: Vec<String> = Vec::with_capacity(keyed.len());
        let mut kept_roots: Vec<PathBuf> = Vec::with_capacity(keyed.len());
        for (key, root) in keyed {
            if !kept_keys
                .iter()
                .any(|parent| StrmDirLockManager::paths_overlap(parent, &key))
            {
                kept_keys.push(key);
                kept_roots.push(root);
            }
        }
        kept_roots
    }

    fn is_eligible_strm_create_candidate(cand: &CreateCandidate, rules: &TaskApplyRules) -> bool {
        if cand.node.is_dir {
            return false;
        }
        if is_excluded_by_keywords(&cand.rel_path, &rules.exclude_kws)
            || (cand.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&cand.rel_path))
        {
            return false;
        }
        let ext = file_ext_lower(&cand.node.name);
        rules.strm_exts.contains(&ext) && !(cand.node.size > 0 && cand.node.size < rules.min_bytes)
    }

    async fn prevalidate_strm_create_candidates(
        candidates: &[CreateCandidate],
        rules: &TaskApplyRules,
        pending_strm_deletes: &[PendingStrmDelete],
        pending_folder_deletes: &[PendingFolderDelete],
    ) -> Result<PrevalidatedStrmCreates> {
        let mut strm_batch_inputs: Vec<(PathBuf, String)> = Vec::new();
        let mut strm_slot_by_cand: Vec<Option<usize>> = Vec::with_capacity(candidates.len());

        for cand in candidates {
            if Self::is_eligible_strm_create_candidate(cand, rules) {
                let slot = strm_batch_inputs.len();
                strm_batch_inputs.push((cand.mapping_strm_root.clone(), cand.rel_path.clone()));
                strm_slot_by_cand.push(Some(slot));
            } else {
                strm_slot_by_cand.push(None);
            }
        }

        if strm_batch_inputs.is_empty() {
            return Ok(PrevalidatedStrmCreates {
                verified_planned_creates: 0,
                strm_slot_by_cand,
                validated_strm_paths: Vec::new(),
            });
        }

        let raw_results = validate_target_strm_paths_batch_async(strm_batch_inputs).await?;
        let mut seen_paths: HashSet<PathBuf> = HashSet::new();
        let mut unique_valid_paths: Vec<PathBuf> = Vec::new();
        for path in raw_results.iter().flatten() {
            if seen_paths.insert(path.clone()) {
                unique_valid_paths.push(path.clone());
            }
        }

        let planned_strm_delete_paths: Vec<PathBuf> = pending_strm_deletes
            .iter()
            .map(|d| d.local_path.clone())
            .collect();
        let planned_folder_delete_paths: Vec<PathBuf> = pending_folder_deletes
            .iter()
            .map(|d| d.local_path.clone())
            .collect();

        let verified_planned_creates = if unique_valid_paths.is_empty() {
            0
        } else {
            tokio::task::spawn_blocking(move || {
                unique_valid_paths
                    .into_iter()
                    .filter(|p| {
                        !p.exists()
                            || planned_strm_delete_paths
                                .iter()
                                .any(|d| crate::path_utils::path_eq(p, d))
                            || planned_folder_delete_paths
                                .iter()
                                .any(|f| crate::path_utils::path_eq_or_starts_with(p, f))
                    })
                    .count()
            })
            .await
            .map_err(|e| anyhow!("校验待新建 STRM 目标状态任务异常: {}", e))?
        };

        Ok(PrevalidatedStrmCreates {
            verified_planned_creates,
            strm_slot_by_cand,
            validated_strm_paths: raw_results.into_iter().map(Some).collect(),
        })
    }

    pub(super) async fn count_existing_strms_for_breaker(
        scan_req: CircuitBreakerScanRequirement,
        recent_net_deletes: usize,
        raw_roots: Vec<PathBuf>,
    ) -> Result<usize> {
        match scan_req {
            CircuitBreakerScanRequirement::NotNeeded => Ok(0),
            CircuitBreakerScanRequirement::Bounded(limit) => {
                let disk_limit = limit.saturating_sub(recent_net_deletes);
                if disk_limit == 0 {
                    return Ok(0);
                }
                let strm_roots = Self::dedupe_and_prune_strm_roots(raw_roots);
                tokio::task::spawn_blocking(move || {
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
                })
                .await
                .map_err(|e| anyhow!("统计存量 STRM 数量任务异常: {}", e))
            }
            CircuitBreakerScanRequirement::Unbounded => {
                let strm_roots = Self::dedupe_and_prune_strm_roots(raw_roots);
                tokio::task::spawn_blocking(move || {
                    strm_roots
                        .iter()
                        .map(|r| count_surviving_main_strms(r))
                        .sum::<usize>()
                })
                .await
                .map_err(|e| anyhow!("统计存量 STRM 数量任务异常: {}", e))
            }
        }
    }

    async fn evaluate_planned_deletes_circuit_breaker(
        &self,
        task: &SyncTask,
        dry_run: bool,
        verified_planned_creates: usize,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
    ) -> Result<(
        Option<PendingApprovalBatch>,
        Option<(CircuitBreakerReason, String)>,
    )> {
        let planned_strm_deletes: usize = plan.pending_strm_deletes.len()
            + plan
                .pending_folder_deletes
                .iter()
                .map(|d| d.est_strm_count)
                .sum::<usize>();
        let planned_strm_creates = stats.strm_created.saturating_add(verified_planned_creates);
        let current_net_deletes = planned_strm_deletes.saturating_sub(planned_strm_creates);

        let trigger_reason = if dry_run || current_net_deletes == 0 {
            None
        } else {
            let recent_net_deletes = self.recent_task_delete_count(&task.id).await?;
            let effective_net_deletes = current_net_deletes.saturating_add(recent_net_deletes);
            let scan_req = Self::circuit_breaker_scan_requirement(
                task.circuit_breaker_enabled,
                task.max_delete_count,
                task.max_delete_ratio,
                effective_net_deletes,
                0,
            );
            let disk_existing_strms = Self::count_existing_strms_for_breaker(
                scan_req,
                recent_net_deletes,
                std::mem::take(&mut plan.strm_roots),
            )
            .await?;
            let total_existing_strms = disk_existing_strms.saturating_add(recent_net_deletes);
            Self::evaluate_circuit_breaker_with_window(
                task.circuit_breaker_enabled,
                task.max_delete_count,
                task.max_delete_ratio,
                current_net_deletes,
                recent_net_deletes,
                super::INCREMENTAL_DELETE_WINDOW_MINS,
                total_existing_strms,
            )
        };

        if let Some(trigger) = trigger_reason {
            let mut seen_meta = HashSet::new();
            let delete_meta_paths: Vec<String> = plan
                .pending_meta_deletes
                .iter()
                .map(|d| d.local_path.to_string_lossy().to_string())
                .filter(|p| seen_meta.insert(p.clone()))
                .collect();
            let batch = PendingApprovalBatch {
                id: Uuid::new_v4().to_string(),
                kind: ApprovalBatchKind::DeleteCircuitBreaker,
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                created_at: Utc::now(),
                reason: trigger.message,
                breaker_meta: Some(trigger.meta),
                delete_strm_paths: plan
                    .pending_strm_deletes
                    .iter()
                    .map(|d| d.local_path.to_string_lossy().to_string())
                    .collect(),
                delete_folder_paths: plan
                    .pending_folder_deletes
                    .iter()
                    .map(|d| d.local_path.to_string_lossy().to_string())
                    .collect(),
                delete_meta_paths,
                oversized_meta_items: Vec::new(),
            };
            plan.pending_strm_deletes.clear();
            plan.pending_folder_deletes.clear();
            plan.pending_meta_deletes.clear();
            stats.circuit_breaker_triggered = true;
            stats.pending_approval_id = Some(batch.id.clone());
            plan.extra_broadcasts.push(PendingBroadcast {
                event_kind: "circuit_breaker".into(),
                title: "StrmFlow 删除阈值拦截告警".into(),
                body: batch.reason.clone(),
            });
            let log_info = (trigger.reason, batch.reason.clone());
            return Ok((Some(batch), Some(log_info)));
        }

        Ok((None, None))
    }

    async fn run_blocking_local_deletes(
        pending_folder_deletes: Vec<PendingFolderDelete>,
        pending_strm_deletes: Vec<PendingStrmDelete>,
        pending_meta_deletes: Vec<PendingMetaDelete>,
        cfg: LocalDeleteConfig,
    ) -> Result<LocalDeleteOutcome> {
        tokio::task::spawn_blocking(move || -> Result<LocalDeleteOutcome> {
            let mut folders_fast_deleted = 0usize;
            let mut strm_deleted = 0usize;
            let mut meta_deleted_or_gc = 0usize;
            let mut sample_actions: Vec<String> = Vec::new();
            let mut events: Vec<DownstreamChangeEvent> = Vec::new();
            let mut errors: Vec<String> = Vec::new();
            let mut covered_folders: Vec<PathBuf> = Vec::new();

            for item in &pending_folder_deletes {
                if !item.local_path.exists() {
                    continue;
                }
                let f_res = match smart_delete_local_folder_subtree(
                    &item.mapping_strm_root,
                    &item.local_path,
                    &cfg.meta_exts,
                    cfg.protect_subs,
                    cfg.direct_fastpath,
                    cfg.dry_run,
                ) {
                    Ok(res) => res,
                    Err(e) => {
                        errors.push(format!("删除本地目录失败 {}: {}", item.rel_label, e));
                        continue;
                    }
                };
                if f_res.used_direct_fastpath {
                    folders_fast_deleted += 1;
                }
                strm_deleted += f_res.deleted_strm_count;
                meta_deleted_or_gc += f_res.deleted_meta_count;
                covered_folders.push(item.local_path.clone());
                if sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                    sample_actions.push(format!(
                        "[-目录] {} (-{} STRM)",
                        item.rel_label, f_res.deleted_strm_count
                    ));
                }
                events.push(DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "folder".into(),
                    is_dir: true,
                    cloud_rel_path: item.cloud_full_path.clone(),
                    local_path: item.local_path.to_string_lossy().to_string(),
                    file_size: 0,
                });
            }

            let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
            for item in &pending_strm_deletes {
                if covered_folders
                    .iter()
                    .any(|cf| item.local_path.starts_with(cf))
                {
                    continue;
                }
                if !item.local_path.exists() {
                    continue;
                }
                if !cfg.dry_run {
                    match std::fs::remove_file(&item.local_path) {
                        Ok(()) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(e) => {
                            errors.push(format!("删除本地 STRM 失败 {}: {}", item.rel_label, e));
                            continue;
                        }
                    }
                }
                strm_deleted += 1;
                if sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                    sample_actions.push(format!("[-STRM] {}", item.rel_label));
                }
                events.push(DownstreamChangeEvent {
                    action: "delete".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: item.cloud_full_path.clone(),
                    local_path: item.local_path.to_string_lossy().to_string(),
                    file_size: 0,
                });
                if cfg.enable_gc {
                    gc_batches_by_root
                        .entry(item.mapping_strm_root.clone())
                        .or_default()
                        .push(item.local_path.clone());
                }
            }
            for (m_strm_root, batch_paths) in gc_batches_by_root {
                if let Ok(gc_paths) = gc_after_strms_deleted_batch(
                    &m_strm_root,
                    &batch_paths,
                    cfg.protect_subs,
                    cfg.clean_empty,
                    cfg.dry_run,
                ) {
                    meta_deleted_or_gc += gc_paths.len();
                }
            }
            for item in &pending_meta_deletes {
                if covered_folders
                    .iter()
                    .any(|cf| crate::path_utils::path_eq_or_starts_with(&item.local_path, cf))
                {
                    continue;
                }
                if !item.local_path.exists() {
                    continue;
                }
                if !cfg.dry_run {
                    match std::fs::remove_file(&item.local_path) {
                        Ok(()) => {}
                        Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
                        Err(e) => {
                            errors.push(format!("{} {}: {}", item.error_prefix, item.rel_label, e));
                            continue;
                        }
                    }
                }
                meta_deleted_or_gc += 1;
                if let Some(ref action) = item.sample_action {
                    if sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                        sample_actions.push(action.clone());
                    }
                }
                if let Some(ref ev) = item.downstream_event {
                    events.push(ev.clone());
                }
            }

            Ok(LocalDeleteOutcome {
                folders_fast_deleted,
                strm_deleted,
                meta_deleted_or_gc,
                sample_actions,
                events,
                errors,
            })
        })
        .await
        .map_err(|e| anyhow!("执行本地删除任务异常: {}", e))?
    }

    /// Pure existence check for pre-breaker pruning: only returns `false` when `symlink_metadata`
    /// confirms `NotFound`. Permission/ACL/directory errors still return `true` so they cannot
    /// shrink `planned_strm_deletes` and bypass the delete circuit breaker.
    async fn path_exists_or_inaccessible(path: &Path) -> bool {
        !matches!(
            tokio::fs::symlink_metadata(path).await,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound
        )
    }

    fn probe_deletable_file(path: &Path) -> std::io::Result<bool> {
        let meta = match std::fs::symlink_metadata(path) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
            Err(e) => return Err(e),
        };
        if meta.is_dir() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::IsADirectory,
                "is a directory",
            ));
        }
        #[cfg(windows)]
        {
            std::fs::OpenOptions::new().write(true).open(path)?;
        }
        Ok(true)
    }

    async fn probe_pending_file_deletes(
        plan: &mut TaskApplyPlan,
        stats: &mut SyncExecutionStats,
    ) -> Result<()> {
        if plan.pending_strm_deletes.is_empty() && plan.pending_meta_deletes.is_empty() {
            return Ok(());
        }
        let folder_paths: Vec<PathBuf> = plan
            .pending_folder_deletes
            .iter()
            .map(|d| d.local_path.clone())
            .collect();
        let strms = std::mem::take(&mut plan.pending_strm_deletes);
        let metas = std::mem::take(&mut plan.pending_meta_deletes);
        let (kept_strms, kept_metas, errors) = tokio::task::spawn_blocking(move || {
            let mut kept_strms = Vec::with_capacity(strms.len());
            let mut kept_metas = Vec::with_capacity(metas.len());
            let mut errors = Vec::new();
            for item in strms {
                if folder_paths
                    .iter()
                    .any(|cf| item.local_path.starts_with(cf))
                {
                    kept_strms.push(item);
                    continue;
                }
                match Self::probe_deletable_file(&item.local_path) {
                    Ok(true) => kept_strms.push(item),
                    Ok(false) => {}
                    Err(e) => {
                        errors.push(format!("删除本地 STRM 失败 {}: {}", item.rel_label, e));
                    }
                }
            }
            for item in metas {
                if folder_paths
                    .iter()
                    .any(|cf| crate::path_utils::path_eq_or_starts_with(&item.local_path, cf))
                {
                    kept_metas.push(item);
                    continue;
                }
                match Self::probe_deletable_file(&item.local_path) {
                    Ok(true) => kept_metas.push(item),
                    Ok(false) => {}
                    Err(e) => {
                        errors.push(format!("{} {}: {}", item.error_prefix, item.rel_label, e));
                    }
                }
            }
            (kept_strms, kept_metas, errors)
        })
        .await
        .map_err(|e| anyhow!("预检本地删除目标任务异常: {}", e))?;

        plan.pending_strm_deletes = kept_strms;
        plan.pending_meta_deletes = kept_metas;
        stats.errors.extend(errors);
        Ok(())
    }

    async fn stage_create_candidates(
        env: &TaskApplyEnv<'_>,
        stats: &mut SyncExecutionStats,
        plan: &TaskApplyPlan,
        strm_slot_by_cand: &[Option<usize>],
    ) -> Result<(
        Vec<CandidateEventSlot>,
        Vec<PendingMetaDl>,
        Vec<MetaUploadItem>,
        Vec<PendingOversizedMetaItem>,
    )> {
        let mut candidate_events: Vec<CandidateEventSlot> = Vec::new();
        let mut pending_meta_dls: Vec<PendingMetaDl> = Vec::new();
        let mut pending_meta_ups: Vec<MetaUploadItem> = Vec::new();
        let mut pending_oversized_meta: Vec<PendingOversizedMetaItem> = Vec::new();
        let mut staged_meta_dsts: HashSet<PathBuf> = HashSet::new();
        let mut upload_preload_budget =
            crate::metadata_transfer::UploadPreloadBudget::default_caps();
        let planned_delete_files: Vec<PathBuf> = plan
            .pending_meta_deletes
            .iter()
            .map(|d| d.local_path.clone())
            .collect();
        let planned_delete_folders: Vec<PathBuf> = plan
            .pending_folder_deletes
            .iter()
            .map(|d| d.local_path.clone())
            .collect();
        let planned_delete_strms: Vec<PathBuf> = plan
            .pending_strm_deletes
            .iter()
            .map(|d| d.local_path.clone())
            .collect();

        for (cand, strm_slot) in plan.create_candidates.iter().zip(strm_slot_by_cand.iter()) {
            if let Some(slot_idx) = strm_slot {
                candidate_events.push(CandidateEventSlot::PendingStrm(*slot_idx));
                continue;
            }
            if is_excluded_by_keywords(&cand.rel_path, &env.rules.exclude_kws) {
                continue;
            }
            if cand.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&cand.rel_path) {
                continue;
            }
            let ext = file_ext_lower(&cand.node.name);
            if env.rules.strm_exts.contains(&ext) {
                continue;
            }
            if env.rules.meta_exts.contains(&ext) {
                if let Some(dl_idx) = Self::stage_or_upload_cloud_meta_item(
                    StageCloudMetaItemReq {
                        task: &cand.scoped_task,
                        node: &cand.node,
                        full_cp: &cand.full_cloud_path,
                        rel_path: &cand.rel_path,
                        strm_root: &cand.mapping_strm_root,
                        upload_exts: &env.rules.upload_exts,
                        planned_delete_files: &planned_delete_files,
                        planned_delete_folders: &planned_delete_folders,
                        planned_delete_strms: &planned_delete_strms,
                        dry_run: env.dry_run,
                    },
                    stats,
                    &mut pending_meta_dls,
                    &mut staged_meta_dsts,
                    &mut pending_meta_ups,
                    &mut pending_oversized_meta,
                    &mut upload_preload_budget,
                )
                .await
                {
                    candidate_events.push(CandidateEventSlot::PendingMeta(dl_idx));
                }
            }
        }

        Ok((
            candidate_events,
            pending_meta_dls,
            pending_meta_ups,
            pending_oversized_meta,
        ))
    }

    async fn execute_strm_create_candidates(
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        plan: &mut TaskApplyPlan,
        mut prevalidated_strms: PrevalidatedStrmCreates,
    ) -> Result<Vec<Option<DownstreamChangeEvent>>> {
        let candidates = std::mem::take(&mut plan.create_candidates);
        let mut strm_events: Vec<Option<DownstreamChangeEvent>> =
            vec![None; prevalidated_strms.validated_strm_paths.len()];

        for (cand, strm_slot) in candidates
            .into_iter()
            .zip(prevalidated_strms.strm_slot_by_cand)
        {
            let Some(idx) = strm_slot else {
                continue;
            };
            let strm_res = prevalidated_strms
                .validated_strm_paths
                .get_mut(idx)
                .and_then(Option::take)
                .unwrap_or_else(|| Err(anyhow!("缺少批量 STRM 路径校验结果")));
            let strm_path = match strm_res {
                Ok(p) => p,
                Err(e) => {
                    tracing::warn!(
                        rel = %cand.rel_path,
                        error = %e,
                        "Skipping unsafe STRM path in incremental sync"
                    );
                    stats.errors.push(format!("{}: {}", cand.rel_path, e));
                    continue;
                }
            };
            let link = build_strm_content(&cand.scoped_task, &cand.full_cloud_path, &cand.rel_path);
            let outcome = match write_strm_if_changed_async(
                strm_path.clone(),
                link,
                cand.scoped_task.force_overwrite_strm,
                dry_run,
            )
            .await
            {
                Ok(outcome) => outcome,
                Err(e) => {
                    stats
                        .errors
                        .push(format!("写入本地 STRM 失败 {}: {}", cand.rel_path, e));
                    continue;
                }
            };
            let mut single = Vec::new();
            Self::record_strm_write_outcome(
                outcome,
                cand.full_cloud_path,
                cand.rel_path,
                strm_path,
                cand.node.size,
                stats,
                &mut single,
            );
            if let Some(CandidateEventSlot::Ready(ev)) = single.into_iter().next() {
                if let Some(slot) = strm_events.get_mut(idx) {
                    *slot = Some(ev);
                }
            }
        }

        Ok(strm_events)
    }

    fn resolve_strm_candidate_slots(
        candidate_events: &mut Vec<CandidateEventSlot>,
        mut strm_events: Vec<Option<DownstreamChangeEvent>>,
    ) {
        let existing = std::mem::take(candidate_events);
        for slot in existing {
            match slot {
                CandidateEventSlot::PendingStrm(idx) => {
                    if let Some(ev) = strm_events.get_mut(idx).and_then(Option::take) {
                        candidate_events.push(CandidateEventSlot::Ready(ev));
                    }
                }
                other => candidate_events.push(other),
            }
        }
    }

    fn record_strm_write_outcome(
        outcome: StrmWriteOutcome,
        full_cp: String,
        rel_path: String,
        strm_path: PathBuf,
        file_size: i64,
        stats: &mut SyncExecutionStats,
        candidate_events: &mut Vec<CandidateEventSlot>,
    ) {
        match outcome {
            StrmWriteOutcome::Created => {
                stats.strm_created += 1;
                if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                    stats.sample_actions.push(format!("[+STRM] {}", rel_path));
                }
                candidate_events.push(CandidateEventSlot::Ready(DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: full_cp,
                    local_path: strm_path.to_string_lossy().to_string(),
                    file_size,
                }));
            }
            StrmWriteOutcome::Updated => {
                stats.strm_updated += 1;
                if stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                    stats.sample_actions.push(format!("[~STRM] {}", rel_path));
                }
                candidate_events.push(CandidateEventSlot::Ready(DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "strm".into(),
                    is_dir: false,
                    cloud_rel_path: full_cp,
                    local_path: strm_path.to_string_lossy().to_string(),
                    file_size,
                }));
            }
            StrmWriteOutcome::Unchanged => {}
        }
    }

    fn resolve_meta_candidate_slots(
        candidate_events: &mut Vec<CandidateEventSlot>,
        mut meta_events: Vec<Option<DownstreamChangeEvent>>,
    ) {
        let existing = std::mem::take(candidate_events);
        for slot in existing {
            match slot {
                CandidateEventSlot::PendingMeta(idx) => {
                    if let Some(ev) = meta_events.get_mut(idx).and_then(Option::take) {
                        candidate_events.push(CandidateEventSlot::Ready(ev));
                    }
                }
                other => candidate_events.push(other),
            }
        }
    }

    async fn stage_pending_meta_downloads(
        &self,
        ctx: &TaskDeferredTransferCtx<'_>,
        pending_meta_dls: Vec<PendingMetaDl>,
        cached_read_pool: &mut Option<ResolvedReadPool>,
        stats: &mut SyncExecutionStats,
    ) -> Result<Option<StagedMetaDownloadBatch>> {
        if ctx.task_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }
        if pending_meta_dls.is_empty() {
            return Ok(None);
        }

        if cached_read_pool.is_none() {
            *cached_read_pool = Some(
                self.resolve_drive_read_pool_cached(ctx.drive, ctx.acc)
                    .await,
            );
        }
        let read_pool = cached_read_pool.as_ref().expect("cached read pool");
        let stage_parent = PathBuf::from(&ctx.task.strm_output_dir);
        let mut batch = self
            .download_meta_to_stage(
                pending_meta_dls,
                StagedMetaDownloadReq {
                    stage_parent: &stage_parent,
                    lock_roots: ctx.lock_roots,
                    drive_id: &ctx.drive.drive_id,
                    read_pool,
                    num_threads: ctx.task.num_threads,
                    meta_download_cap: ctx.task.meta_download_cap,
                    job_id: ctx.job_id,
                    task_ctrl: ctx.task_ctrl,
                },
            )
            .await;
        if batch.was_cancelled {
            batch.cleanup_async().await;
            bail!("任务已取消");
        }
        stats.errors.extend(std::mem::take(&mut batch.errors));
        Ok(Some(batch))
    }

    async fn flush_pending_meta_uploads(
        &self,
        ctx: &TaskDeferredTransferCtx<'_>,
        pending_meta_ups: Vec<MetaUploadItem>,
        stats: &mut SyncExecutionStats,
    ) -> Result<Vec<CloudNode>> {
        if ctx.task_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }
        if pending_meta_ups.is_empty() {
            return Ok(Vec::new());
        }
        let (w_accts, w_pkey, w_strat, w_cd) = self
            .resolve_drive_write_pool(ctx.drive, ctx.acc, None, false)
            .await;
        if w_accts.is_empty() {
            let warn_msg = "元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）"
                .to_string();
            self.emit_log(
                "WARN",
                "MetaUpload",
                format!("任务 '{}' {}", ctx.task.name, warn_msg),
            );
            stats.errors.push(warn_msg);
            return Ok(Vec::new());
        }
        let up_conc = Self::resolve_meta_upload_streams(
            ctx.task.meta_upload_streams,
            w_accts.len(),
            ctx.task.meta_upload_cap,
            pending_meta_ups.len(),
        );
        let write_pool = MetaWritePool {
            accounts: Arc::new(w_accts),
            pool_key: w_pkey,
            strategy: w_strat,
            cooldown_base_secs: w_cd,
        };
        let pipeline = MetadataTransferPipeline::new(self.gdrive.clone(), self.db.clone());
        let up_outcome = pipeline
            .upload_batch(
                pending_meta_ups,
                &write_pool,
                MetaUploadOptions {
                    concurrency: up_conc,
                    use_resumable: false,
                    upsert_node_immediately: false,
                    control: ctx.task_ctrl.cloned(),
                },
            )
            .await;

        let mut uploaded_nodes = Vec::with_capacity(up_outcome.uploaded_items.len());
        let mut self_upload_marks: Vec<(String, String)> =
            Vec::with_capacity(up_outcome.uploaded_items.len());
        for (_rel_s, up_node) in up_outcome.uploaded_items {
            stats.meta_uploaded += 1;
            self_upload_marks.push((up_node.id.clone(), up_node.md5_checksum.clone()));
            uploaded_nodes.push(up_node);
        }
        for (_rel, err) in up_outcome.errors {
            stats.errors.push(err);
        }
        if !self_upload_marks.is_empty() {
            let _ = self
                .db
                .run_blocking_write(move |db| {
                    for (fid, md5) in &self_upload_marks {
                        let _ = db.record_self_upload(fid, md5);
                    }
                    Ok(())
                })
                .await;
        }
        if up_outcome.was_cancelled {
            bail!("任务已取消");
        }
        Ok(uploaded_nodes)
    }

    async fn append_created_or_moved_dir_events(plan: &mut TaskApplyPlan) -> Result<()> {
        let created_or_moved_dirs = std::mem::take(&mut plan.created_or_moved_dirs);
        if created_or_moved_dirs.is_empty() {
            return Ok(());
        }
        let existing_dirs = tokio::task::spawn_blocking(move || {
            created_or_moved_dirs
                .into_iter()
                .filter(|(local_dir, _)| local_dir.exists())
                .collect::<Vec<_>>()
        })
        .await
        .map_err(|e| anyhow!("检查目录状态任务异常: {}", e))?;
        for (local_dir, cloud_dir) in existing_dirs {
            plan.downstream_events.push(DownstreamChangeEvent {
                action: "create".into(),
                media_kind: "folder".into(),
                is_dir: true,
                cloud_rel_path: cloud_dir,
                local_path: local_dir.to_string_lossy().to_string(),
                file_size: 0,
            });
        }
        Ok(())
    }

    async fn build_task_apply_downstream(
        &self,
        task: &SyncTask,
        drive: &DriveRecord,
        cfg: &AppConfig,
        dry_run: bool,
        stats: &SyncExecutionStats,
        plan: TaskApplyPlan,
    ) -> Option<PendingTaskDownstream> {
        if dry_run || (plan.downstream_events.is_empty() && plan.extra_broadcasts.is_empty()) {
            return None;
        }
        if !plan.downstream_events.is_empty() {
            self.record_downstream_media_activities(
                task,
                &plan.downstream_events,
                stats.meta_deleted_or_gc,
            )
            .await;
        }
        Some(PendingTaskDownstream {
            cfg: cfg.clone(),
            task_name: task.name.clone(),
            drive_id: drive.drive_id.clone(),
            protected_roots: plan.protected_roots,
            downstream_events: plan.downstream_events,
            broadcast_event: "realtime_strm".into(),
            broadcast_title: "StrmFlow 实时同步播报".into(),
            stats: stats.clone(),
            extra_broadcasts: plan.extra_broadcasts,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::Database;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;
    use tempfile::TempDir;

    #[tokio::test]
    async fn test_probe_prunes_already_deleted_strms_before_circuit_breaker_on_retry() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("probe_cb.db")).unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 5.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        // Only one of the two planned STRM deletes still exists on disk; the other was already
        // deleted before a deferred retry.
        let existing_strm = strm_root.join("StillHere.strm");
        std::fs::write(&existing_strm, "/mnt/Movies/StillHere.mkv").unwrap();
        // Keep enough surviving STRMs so max_delete_ratio does not trip for 1 delete.
        for i in 0..10 {
            std::fs::write(strm_root.join(format!("Keep{}.strm", i)), "x").unwrap();
        }

        let drive = DriveRecord {
            drive_id: "drv_probe".into(),
            account_id: "acc_probe".into(),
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
            total_nodes: 0,
        };
        let task = SyncTask {
            id: "task_probe_cb".into(),
            name: "ProbeCB".into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: drive.drive_id.clone(),
            local_mount_root: String::new(),
            strm_output_dir: strm_root.to_string_lossy().to_string(),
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
            // Threshold is 2: without probing first, 2 deleted cloud nodes would falsely trip
            // the circuit breaker even though only 1 STRM remains on disk.
            max_delete_count: 2,
            max_delete_ratio: 0.99,
            last_run_at: None,
            last_status: String::new(),
        };

        let changes = vec![
            ResolvedCloudChange {
                file_id: "f_gone_removed".into(),
                is_dir: false,
                old_path: Some("/Movies/AlreadyGone.mkv".into()),
                new_path: None,
                old_parent_id: "drv_probe".into(),
                old_name: "AlreadyGone.mkv".into(),
                old_md5: String::new(),
                old_size: 1024,
                new_node: None,
                deleted_subtree_files: 0,
            },
            ResolvedCloudChange {
                file_id: "f_gone_moved".into(),
                is_dir: false,
                old_path: Some("/Movies/AlreadyMovedGone.mkv".into()),
                new_path: Some("/Movies/RenamedTarget.mkv".into()),
                old_parent_id: "drv_probe".into(),
                old_name: "AlreadyMovedGone.mkv".into(),
                old_md5: String::new(),
                old_size: 1024,
                new_node: Some(CloudNode {
                    id: "f_gone_moved".into(),
                    drive_id: "drv_probe".into(),
                    parent_id: "drv_probe".into(),
                    name: "RenamedTarget.mkv".into(),
                    mime_type: "video/x-matroska".into(),
                    is_dir: false,
                    size: 1024,
                    md5_checksum: String::new(),
                    modified_time: 100,
                    shortcut_target_id: String::new(),
                    shortcut_target_mime: String::new(),
                    trashed: false,
                }),
                deleted_subtree_files: 0,
            },
            ResolvedCloudChange {
                file_id: "f_here".into(),
                is_dir: false,
                old_path: Some("/Movies/StillHere.mkv".into()),
                new_path: None,
                old_parent_id: "drv_probe".into(),
                old_name: "StillHere.mkv".into(),
                old_md5: String::new(),
                old_size: 1024,
                new_node: None,
                deleted_subtree_files: 0,
            },
        ];
        let snapshot = IncrementalApplySnapshot::default();

        let planned = coord
            .plan_task_local_changes_snapshot(
                &task,
                &drive,
                &changes,
                &snapshot,
                "ManualIncremental",
                false,
            )
            .await
            .unwrap();

        assert!(
            !planned.stats.circuit_breaker_triggered,
            "already-deleted local STRMs (removed or moved) must not count toward delete circuit breaker"
        );
        assert!(planned.deferred_pending_approval.is_none());
        assert_eq!(
            planned.plan.pending_strm_deletes.len(),
            1,
            "only the existing local STRM must remain in pending_strm_deletes"
        );
        assert_eq!(
            planned.plan.pending_strm_deletes[0].local_path,
            existing_strm
        );

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_unprobeable_and_permission_denied_strms_do_not_bypass_circuit_breaker() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("probe_eacces_cb.db")).unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 5.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        let normal_strm = strm_root.join("Normal.strm");
        std::fs::write(&normal_strm, "/mnt/Movies/Normal.mkv").unwrap();
        // Directory at a .strm path fails probe_deletable_file with IsADirectory on all platforms.
        let dir_obstruction_strm = strm_root.join("DirBlocked.strm");
        std::fs::create_dir_all(&dir_obstruction_strm).unwrap();

        #[cfg(unix)]
        let (locked_dir, locked_strm) = {
            use std::os::unix::fs::PermissionsExt;
            let dir = strm_root.join("Locked");
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("Denied.strm");
            std::fs::write(&file, "/mnt/Movies/Locked/Denied.mkv").unwrap();
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
            std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o555)).unwrap();
            (dir, file)
        };

        for i in 0..10 {
            std::fs::write(strm_root.join(format!("Keep{}.strm", i)), "x").unwrap();
        }

        let drive = DriveRecord {
            drive_id: "drv_eacces".into(),
            account_id: "acc_eacces".into(),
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
            total_nodes: 0,
        };
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut expected_count = 2usize;
        #[cfg_attr(not(unix), allow(unused_mut))]
        let mut changes = vec![
            ResolvedCloudChange {
                file_id: "f_norm".into(),
                is_dir: false,
                old_path: Some("/Movies/Normal.mkv".into()),
                new_path: None,
                old_parent_id: "drv_eacces".into(),
                old_name: "Normal.mkv".into(),
                old_md5: String::new(),
                old_size: 1024,
                new_node: None,
                deleted_subtree_files: 0,
            },
            ResolvedCloudChange {
                file_id: "f_dir".into(),
                is_dir: false,
                old_path: Some("/Movies/DirBlocked.mkv".into()),
                new_path: None,
                old_parent_id: "drv_eacces".into(),
                old_name: "DirBlocked.mkv".into(),
                old_md5: String::new(),
                old_size: 1024,
                new_node: None,
                deleted_subtree_files: 0,
            },
        ];
        #[cfg(unix)]
        {
            expected_count += 1;
            changes.push(ResolvedCloudChange {
                file_id: "f_denied".into(),
                is_dir: false,
                old_path: Some("/Movies/Locked/Denied.mkv".into()),
                new_path: None,
                old_parent_id: "drv_eacces".into(),
                old_name: "Denied.mkv".into(),
                old_md5: String::new(),
                old_size: 1024,
                new_node: None,
                deleted_subtree_files: 0,
            });
        }

        let task = SyncTask {
            id: "task_eacces_cb".into(),
            name: "EaccesCB".into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: drive.drive_id.clone(),
            local_mount_root: String::new(),
            strm_output_dir: strm_root.to_string_lossy().to_string(),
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
            // Threshold is expected_count - 1 (breaker triggers on > max_delete_count): dropping
            // any PermissionDenied / IsADirectory entry before circuit-breaker evaluation would
            // shrink the count to <= max_delete_count and bypass the breaker.
            max_delete_count: expected_count - 1,
            max_delete_ratio: 0.99,
            last_run_at: None,
            last_status: String::new(),
        };

        let snapshot = IncrementalApplySnapshot::default();
        let planned = coord
            .plan_task_local_changes_snapshot(
                &task,
                &drive,
                &changes,
                &snapshot,
                "ManualIncremental",
                false,
            )
            .await
            .unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&locked_dir, std::fs::Permissions::from_mode(0o755));
            let _ = std::fs::set_permissions(&locked_strm, std::fs::Permissions::from_mode(0o644));
        }

        assert!(
            planned.stats.circuit_breaker_triggered,
            "PermissionDenied and unprobeable paths must still count toward delete circuit breaker"
        );
        assert!(
            planned.stats.errors.is_empty(),
            "probe_pending_file_deletes must not run or pollute stats.errors when circuit breaker triggers: {:?}",
            planned.stats.errors
        );
        let batch = planned
            .deferred_pending_approval
            .expect("circuit breaker must produce a PendingApprovalBatch");
        assert_eq!(batch.delete_strm_paths.len(), expected_count);
        assert!(batch
            .delete_strm_paths
            .contains(&normal_strm.to_string_lossy().to_string()));
        assert!(batch
            .delete_strm_paths
            .contains(&dir_obstruction_strm.to_string_lossy().to_string()));
        #[cfg(unix)]
        assert!(batch
            .delete_strm_paths
            .contains(&locked_strm.to_string_lossy().to_string()));

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_deferred_skip_local_deletes_cleans_up_staged_meta_downloads() {
        let tmp = TempDir::new().unwrap();
        let db = Database::open(&tmp.path().join("defer_stage_cleanup.db")).unwrap();
        let cfg = db.load_config().unwrap();
        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 5.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        );

        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        let old_strm = strm_root.join("Old.strm");
        std::fs::write(&old_strm, "old").unwrap();

        let stage_dir = strm_root.join(".stage_test_cleanup");
        std::fs::create_dir_all(&stage_dir).unwrap();
        let staged_file = stage_dir.join("0.tmp");
        std::fs::write(&staged_file, "<movie/>").unwrap();
        let target_meta = strm_root.join("New.nfo");

        let drive = DriveRecord {
            drive_id: "drv_stage".into(),
            account_id: "acc_stage".into(),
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
            total_nodes: 0,
        };
        let task = SyncTask {
            id: "task_stage".into(),
            name: "StageCleanup".into(),
            enabled: true,
            drive_id: drive.drive_id.clone(),
            cloud_monitor_path: "/Movies".into(),
            cloud_monitor_folder_id: drive.drive_id.clone(),
            local_mount_root: String::new(),
            strm_output_dir: strm_root.to_string_lossy().to_string(),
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
            download_missing_meta: true,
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

        let changes = vec![ResolvedCloudChange {
            file_id: "f_old".into(),
            is_dir: false,
            old_path: Some("/Movies/Old.mkv".into()),
            new_path: None,
            old_parent_id: "drv_stage".into(),
            old_name: "Old.mkv".into(),
            old_md5: String::new(),
            old_size: 1024,
            new_node: None,
            deleted_subtree_files: 0,
        }];
        let mut planned = coord
            .plan_task_local_changes_snapshot(
                &task,
                &drive,
                &changes,
                &IncrementalApplySnapshot::default(),
                "ManualIncremental",
                false,
            )
            .await
            .unwrap();
        assert!(
            !planned.strms_applied_pre_commit,
            "pending delete must defer STRM creates"
        );
        planned.staged_meta_downloads = Some(StagedMetaDownloadBatch::new_for_test(
            stage_dir.clone(),
            vec![(
                0,
                staged_file,
                target_meta.clone(),
                "New.nfo".into(),
                DownstreamChangeEvent {
                    action: "create".into(),
                    media_kind: "metadata".into(),
                    is_dir: false,
                    cloud_rel_path: "/Movies/New.nfo".into(),
                    local_path: target_meta.to_string_lossy().to_string(),
                    file_size: 8,
                },
            )],
        ));

        let (stats, _pd, actual_net_deletes, _telemetry) = coord
            .apply_committed_task_local_changes(&task, &drive, &cfg, false, true, planned)
            .await
            .unwrap();

        assert_eq!(actual_net_deletes, 0);
        assert_eq!(stats.meta_downloaded, 0);
        assert!(old_strm.exists(), "deferred skip must keep old STRM");
        assert!(
            !target_meta.exists(),
            "deferred skip with pending deletes must not move staged metadata into place"
        );
        assert!(
            !stage_dir.exists(),
            "deferred skip must clean up temp staging directory"
        );

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn test_execute_local_deletes_and_strm_update_enforce_max_sample_actions() {
        let tmp = tempfile::TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();

        let total = crate::engine::MAX_SAMPLE_ACTIONS + 25;
        let mut pending_strm_deletes = Vec::with_capacity(total);
        for idx in 0..total {
            let p = strm_root.join(format!("ep_{idx:03}.strm"));
            std::fs::write(&p, "http://example/video.mkv").unwrap();
            pending_strm_deletes.push(PendingStrmDelete {
                local_path: p,
                rel_label: format!("Show/ep_{idx:03}.strm"),
                mapping_strm_root: strm_root.clone(),
                cloud_full_path: format!("/Shows/Show/ep_{idx:03}.mkv"),
            });
        }

        let outcome = SyncCoordinator::run_blocking_local_deletes(
            Vec::new(),
            pending_strm_deletes,
            Vec::new(),
            LocalDeleteConfig {
                meta_exts: HashSet::new(),
                protect_subs: false,
                direct_fastpath: false,
                enable_gc: false,
                clean_empty: false,
                dry_run: false,
            },
        )
        .await
        .unwrap();

        assert_eq!(outcome.strm_deleted, total);
        assert_eq!(
            outcome.sample_actions.len(),
            crate::engine::MAX_SAMPLE_ACTIONS
        );
        assert!(outcome
            .sample_actions
            .iter()
            .all(|line| line.starts_with("[-STRM] ")));

        let mut stats = SyncExecutionStats::default();
        let mut candidate_events = Vec::new();
        for idx in 0..total {
            SyncCoordinator::record_strm_write_outcome(
                StrmWriteOutcome::Updated,
                format!("/Movies/Movie_{idx:03}.mkv"),
                format!("Movies/Movie_{idx:03}.strm"),
                strm_root.join(format!("Movie_{idx:03}.strm")),
                1024,
                &mut stats,
                &mut candidate_events,
            );
        }
        assert_eq!(stats.strm_updated, total);
        assert_eq!(
            stats.sample_actions.len(),
            crate::engine::MAX_SAMPLE_ACTIONS
        );
        assert_eq!(stats.sample_actions[0], "[~STRM] Movies/Movie_000.strm");
    }
}
