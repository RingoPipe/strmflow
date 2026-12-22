use super::full_sync::{PendingMetaDl, StagedMetaDownloadReq, META_STAGE_DIR_PREFIX};
use super::incremental::{PendingBroadcast, PendingTaskDownstream};
use super::locks::{lock_mutex_cancellable, lock_mutex_owned_cancellable};
use super::overlay::StagedTreeOverlay;
use super::pool::ResolvedReadPool;
use super::SyncCoordinator;
use crate::db::{BlockingReadDb, Database};
use crate::job_control::JobControl;
use crate::metadata::*;
use crate::metadata_transfer::{
    MetaUploadItem, MetaUploadOptions, MetaWritePool, MetadataTransferPipeline, UploadPreloadBudget,
};
use crate::models::*;
use crate::path_utils::{norm_slash_path, PathLookupSet};
use crate::strm::*;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;
use walkdir::WalkDir;

pub(super) fn is_cancelled_error(err: &anyhow::Error) -> bool {
    let msg = err.to_string();
    msg.contains("任务已取消") || msg.contains("已手动停止")
}

pub(super) fn record_full_sync_metrics(
    mode: SyncTriggerMode,
    dry_run: bool,
    stats_and_cancel: Result<(&SyncExecutionStats, bool), &anyhow::Error>,
    ctrl: Option<&JobControl>,
    elapsed_secs: f64,
) {
    if dry_run {
        return;
    }
    let sync_mode = match mode {
        SyncTriggerMode::FullTree => "full_tree",
        SyncTriggerMode::FullLocal => "full_local",
        SyncTriggerMode::IncrementalApi => "incremental",
        SyncTriggerMode::RealtimeWebhook => "realtime_webhook",
    };
    let outcome = match stats_and_cancel {
        Ok((stats, was_cancelled)) => {
            if !stats.errors.is_empty() {
                "error"
            } else if was_cancelled {
                "cancelled"
            } else {
                "success"
            }
        }
        Err(err) => {
            if ctrl.is_some_and(|c| c.is_cancelled()) || is_cancelled_error(err) {
                "cancelled"
            } else {
                "error"
            }
        }
    };
    crate::metrics::record_sync_run(sync_mode, outcome, elapsed_secs);
}

pub(super) struct FullSyncBodyArgs<'a> {
    pub(super) task: SyncTask,
    pub(super) cfg: AppConfig,
    pub(super) mode: SyncTriggerMode,
    pub(super) dry_run: bool,
    pub(super) duplicate_policy: DuplicateStrmPolicy,
    pub(super) mode_override: Option<&'a str>,
    pub(super) skip_empty_history: bool,
    pub(super) existing_job: Option<(String, Arc<JobControl>)>,
    pub(super) pre_sync_tree_notice: Option<String>,
    pub(super) drive_lock_held: bool,
    pub(super) window_overlay: Option<(&'a str, &'a StagedTreeOverlay)>,
}

#[derive(Clone)]
struct FullSyncRules {
    strm_exts: HashSet<String>,
    meta_exts: HashSet<String>,
    upload_exts: HashSet<String>,
    exclude_kws: Vec<String>,
    min_bytes: i64,
    max_meta_bytes: Option<i64>,
}

impl FullSyncRules {
    fn from_task(task: &SyncTask) -> Self {
        Self {
            strm_exts: parse_ext_set(&task.strm_exts),
            meta_exts: parse_ext_set(&task.meta_exts),
            upload_exts: parse_ext_set(&task.upload_meta_whitelist),
            exclude_kws: parse_keywords(&task.exclude_keywords),
            min_bytes: (task.min_video_size_mb as i64) * 1024 * 1024,
            max_meta_bytes: (task.max_meta_size_mb > 0)
                .then(|| (task.max_meta_size_mb as i64).saturating_mul(1024 * 1024)),
        }
    }
}

pub(super) struct PreloadedSubtree {
    pub(super) root_folder_id: String,
    pub(super) items: Vec<(CloudNode, String)>,
}

struct FullSyncSnapshot {
    maybe_drive: Option<DriveRecord>,
    maybe_acc: Option<GoogleAccount>,
    snapshot_start_page_token: Option<String>,
    preloaded_subtrees: Vec<Option<PreloadedSubtree>>,
}

struct RebuiltExpectedSets {
    expected_strm_paths: PathLookupSet,
    expected_meta_paths: PathLookupSet,
    folder_id_entries: HashMap<String, Option<String>>,
    cancelled: bool,
}

struct FullSyncRunState {
    stats: SyncExecutionStats,
    was_cancelled: bool,
    scanned_entries_total: usize,
    last_progress_report: Instant,
    expected_strm_paths: PathLookupSet,
    expected_meta_paths: PathLookupSet,
    downstream_events: Vec<DownstreamChangeEvent>,
    extra_broadcasts: Vec<PendingBroadcast>,
    scanned_roots: Vec<(PathBuf, String)>,
    folder_id_cache: HashMap<String, Option<String>>,
    cached_read_pool: Option<ResolvedReadPool>,
    pending_meta_dls: Vec<PendingMetaDl>,
    pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pending_overwrite_meta_ups: Vec<MetaUploadItem>,
    pending_local_meta_ups: Vec<MetaUploadItem>,
    upload_preload_budget: UploadPreloadBudget,
}

struct FullLocalScanOutcome {
    was_cancelled: bool,
    scanned_entries_total: usize,
    last_progress_report: Instant,
    strm_created: usize,
    strm_updated: usize,
    meta_downloaded: usize,
    meta_oversize_skipped: usize,
    oversized_meta_items: Vec<OversizedMetaSummary>,
    pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    sample_actions: Vec<String>,
    errors: Vec<String>,
    downstream_events: Vec<DownstreamChangeEvent>,
    expected_strm_paths: PathLookupSet,
    expected_meta_paths: PathLookupSet,
}

struct SubtreeDuplicateIndex {
    parent_of: HashMap<String, String>,
    dup_dir_by_id: HashMap<String, (String, usize)>,
    dup_file_by_id: HashMap<String, (String, usize)>,
}

struct FullTreeReconcileOutcome {
    was_cancelled: bool,
    strm_created: usize,
    strm_updated: usize,
    meta_downloaded: usize,
    meta_uploaded: usize,
    meta_oversize_skipped: usize,
    duplicate_conflicts_skipped: usize,
    duplicate_conflicts: Vec<DuplicateStrmConflict>,
    oversized_meta_items: Vec<OversizedMetaSummary>,
    sample_actions: Vec<String>,
    errors: Vec<String>,
    downstream_events: Vec<DownstreamChangeEvent>,
    expected_strm_paths: PathLookupSet,
    expected_meta_paths: PathLookupSet,
    pending_meta_dls: Vec<PendingMetaDl>,
    pending_oversized_meta: Vec<PendingOversizedMetaItem>,
    pending_meta_ups: Vec<MetaUploadItem>,
    upload_preload_budget: UploadPreloadBudget,
}

pub(super) struct LocalOnlyMetaItem {
    pub(super) local_path: PathBuf,
    pub(super) rel_path: String,
    pub(super) ext: String,
    pub(super) cloud_path: String,
}

pub(super) struct OrphanScanResult {
    pub(super) expected_strm_count: usize,
    pub(super) stale_strms: Vec<(PathBuf, PathBuf)>,
    pub(super) local_only_metas: Vec<LocalOnlyMetaItem>,
}

struct FullSyncRunCtx<'a> {
    mode: SyncTriggerMode,
    mode_label: &'a str,
    friendly_action: &'a str,
    dry_run: bool,
    duplicate_policy: DuplicateStrmPolicy,
    skip_empty_history: bool,
    drive_lock_held: bool,
    rules: &'a FullSyncRules,
    task_job_id: &'a str,
    task_ctrl: &'a Arc<JobControl>,
}

struct TreeMappingTarget<'a> {
    drive: &'a DriveRecord,
    mapping: &'a TaskFolderMapping,
    m_strm_root: &'a Path,
}

struct LocalScanCtx {
    coord: SyncCoordinator,
    ctrl: Arc<JobControl>,
    job_id: String,
    task_name: String,
    scoped_task: SyncTask,
    mount_root: PathBuf,
    m_strm_root: PathBuf,
    rules: FullSyncRules,
    dry_run: bool,
    skip_empty_history: bool,
    cur_scanned: usize,
    cur_last_report: Instant,
    base_strm_created: usize,
    sample_room: usize,
}

struct TreeReconcileCtx {
    coord: SyncCoordinator,
    ctrl: Arc<JobControl>,
    job_id: String,
    scoped_task: SyncTask,
    m_strm_root: PathBuf,
    monitor_prefix: String,
    root_folder_id: String,
    rules: FullSyncRules,
    dry_run: bool,
    duplicate_policy: DuplicateStrmPolicy,
    base_strm_created: usize,
    sample_room: usize,
    conflict_room: usize,
}

struct MetaUploadBatchCfg<'a> {
    drive: &'a DriveRecord,
    acc: &'a GoogleAccount,
    meta_upload_streams: usize,
    meta_upload_cap: usize,
    drive_lock_held: bool,
    task_ctrl: &'a Arc<JobControl>,
    empty_pool_error: &'a str,
    record_sample_actions: bool,
}

impl SyncCoordinator {
    /// Core full sync body.
    /// When `drive_lock_held` is false:
    /// - Acquires `strm_dir_locks` for `task.strm_output_dir` BEFORE any `drive_locks` acquisition
    ///   and holds it across the snapshot read, local disk scan/writes, orphan cleanup, and short
    ///   SQLite commits (serializing local disk writers without blocking `drive_locks`).
    /// - Acquires `drive_locks` ONLY for:
    ///   1) a short initial SQLite snapshot read (drive, account, and subtree nodes — optionally
    ///      applying an in-memory `window_overlay` when `start_page_token` matches), and
    ///   2) short SQLite commits (uploaded nodes, pending approval batch, task status/history).
    ///
    /// This keeps `drive_locks` free during `FullLocal` disk scans, `FullTree` reconciliation,
    /// pooled metadata transfers, and orphan cleanups.
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn run_task_full_sync_body_inner(
        &self,
        task: SyncTask,
        cfg: AppConfig,
        mode: SyncTriggerMode,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        mode_override: Option<&str>,
        skip_empty_history: bool,
        existing_job: Option<(String, Arc<JobControl>)>,
        pre_sync_tree_notice: Option<String>,
        drive_lock_held: bool,
        window_overlay: Option<(&str, &StagedTreeOverlay)>,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        let t0 = Instant::now();
        let existing_ctrl = existing_job.as_ref().map(|(_, ctrl)| Arc::clone(ctrl));
        let run_result = self
            .run_task_full_sync_body_unmetered(FullSyncBodyArgs {
                task,
                cfg,
                mode,
                dry_run,
                duplicate_policy,
                mode_override,
                skip_empty_history,
                existing_job,
                pre_sync_tree_notice,
                drive_lock_held,
                window_overlay,
            })
            .await;

        record_full_sync_metrics(
            mode,
            dry_run,
            match &run_result {
                Ok((stats, _, was_cancelled)) => Ok((stats, *was_cancelled)),
                Err(err) => Err(err),
            },
            existing_ctrl.as_deref(),
            t0.elapsed().as_secs_f64(),
        );

        run_result.map(|(stats, pending_downstream, _)| (stats, pending_downstream))
    }

    pub(super) async fn run_task_full_sync_body_unmetered(
        &self,
        args: FullSyncBodyArgs<'_>,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>, bool)> {
        let FullSyncBodyArgs {
            mut task,
            cfg,
            mode,
            dry_run,
            duplicate_policy,
            mode_override,
            skip_empty_history,
            existing_job,
            pre_sync_tree_notice,
            drive_lock_held,
            window_overlay,
        } = args;
        let friendly_action = Self::full_sync_friendly_action(mode, dry_run, mode_override);
        let (_owned_task_job, task_job_id, task_ctrl) =
            self.setup_full_sync_job(&task, friendly_action, existing_job);

        let t0 = Instant::now();
        let mode_label = mode_override.unwrap_or(match mode {
            SyncTriggerMode::FullLocal => "full_local",
            _ => "full_tree",
        });
        let mut state = FullSyncRunState {
            stats: SyncExecutionStats {
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                mode: mode_label.to_string(),
                dry_run,
                ..Default::default()
            },
            was_cancelled: false,
            scanned_entries_total: 0,
            last_progress_report: Instant::now(),
            expected_strm_paths: PathLookupSet::new(),
            expected_meta_paths: PathLookupSet::new(),
            downstream_events: Vec::new(),
            extra_broadcasts: Vec::new(),
            scanned_roots: Vec::new(),
            folder_id_cache: HashMap::new(),
            cached_read_pool: None,
            pending_meta_dls: Vec::new(),
            pending_oversized_meta: Vec::new(),
            pending_overwrite_meta_ups: Vec::new(),
            pending_local_meta_ups: Vec::new(),
            upload_preload_budget: UploadPreloadBudget::default_caps(),
        };
        if let Some(notice) = pre_sync_tree_notice {
            state.stats.sample_actions.push(notice);
        }
        self.update_job_progress(
            &task_job_id,
            "正在扫描目录树并对账 STRM...".to_string(),
            0,
            None,
        );
        if !skip_empty_history {
            self.emit_log(
                "INFO",
                "TaskSync",
                format!("任务 '{}' 开始执行「{}」...", task.name, friendly_action),
            );
        }

        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let task_strm_roots = Self::collect_task_strm_roots(&task);
        // Strict lock ordering: `strm_dir_locks` -> `drive_locks`.
        // Dry runs never mutate local files and must not acquire exclusive directory locks.
        let mut fs_guard = if !dry_run && !drive_lock_held && !task_strm_roots.is_empty() {
            Some(
                self.lock_for_strm_dirs_cancellable(&task_strm_roots, Some(&task_ctrl))
                    .await?,
            )
        } else {
            None
        };
        if !dry_run {
            crate::path_utils::create_dir_all_inheriting_perms_async(&base_strm_root).await?;
        }

        let rules = FullSyncRules::from_task(&task);
        let run_ctx = FullSyncRunCtx {
            mode,
            mode_label,
            friendly_action,
            dry_run,
            duplicate_policy,
            skip_empty_history,
            drive_lock_held,
            rules: &rules,
            task_job_id: &task_job_id,
            task_ctrl: &task_ctrl,
        };
        let mappings = task.effective_mappings();
        let mut snapshot = self
            .load_full_sync_snapshot(
                &task,
                mode,
                &mappings,
                drive_lock_held,
                window_overlay,
                &task_ctrl,
            )
            .await?;

        self.reconcile_full_sync_mappings(
            &task,
            &run_ctx,
            &base_strm_root,
            &mappings,
            &mut snapshot,
            &mut state,
        )
        .await?;

        // Keep `strm_dir_locks` held when no mapping metadata transfers are queued so routine
        // runs enter orphan cleanup without an unnecessary lock release and re-acquisition gap.
        let has_deferred_meta_transfers =
            !state.pending_meta_dls.is_empty() || !state.pending_overwrite_meta_ups.is_empty();
        let mut released_fs_guard = false;
        if has_deferred_meta_transfers && !dry_run && !state.was_cancelled {
            Self::snapshot_pending_meta_dl_parents(&mut state.pending_meta_dls).await?;

            // Release `strm_dir_locks` before slow mapping metadata transfers, and execute them
            // before orphan cleanup so cancelling mid-transfer skips orphan deletion and circuit breaker.
            released_fs_guard = fs_guard.take().is_some();

            self.execute_deferred_full_sync_mapping_meta_transfers(
                &task,
                &run_ctx,
                &base_strm_root,
                &task_strm_roots,
                &snapshot,
                &mut state,
            )
            .await?;
        }

        if task_ctrl.is_cancelled() {
            state.was_cancelled = true;
        }

        if released_fs_guard && !state.was_cancelled {
            match self
                .lock_for_strm_dirs_cancellable(&task_strm_roots, Some(&task_ctrl))
                .await
            {
                Ok(guard) => {
                    fs_guard = Some(guard);
                }
                Err(_) if task_ctrl.is_cancelled() => {
                    state.was_cancelled = true;
                }
                Err(e) => return Err(e),
            }
        }

        if released_fs_guard
            && !dry_run
            && !state.was_cancelled
            && mode != SyncTriggerMode::FullLocal
        {
            self.refresh_expected_sets_if_token_drifted(
                &task,
                &run_ctx,
                &base_strm_root,
                &mappings,
                &mut snapshot,
                &mut state,
            )
            .await?;
        }

        let orphans = self
            .scan_orphan_files(&task, &rules, &task_ctrl, &mut state)
            .await?;
        let mut pending_approval = self
            .execute_or_guard_orphan_strms(
                &task,
                &run_ctx,
                orphans.expected_strm_count,
                orphans.stale_strms,
                &mut state,
            )
            .await?;
        self.reconcile_local_only_metadata(
            &task,
            &run_ctx,
            &snapshot,
            orphans.local_only_metas,
            &mut pending_approval,
            &mut state,
        )
        .await?;
        if let Some((batch, trigger_reason)) = pending_approval {
            self.persist_full_sync_pending_approval(
                &task,
                &run_ctx,
                batch,
                trigger_reason,
                &mut state,
            )
            .await?;
        }

        // Release `strm_dir_locks` before uploading local-only metadata.
        drop(fs_guard.take());

        self.execute_deferred_full_sync_local_meta_uploads(&task, &run_ctx, &snapshot, &mut state)
            .await?;

        state.stats.duration_ms = t0.elapsed().as_millis();
        let was_cancelled = state.was_cancelled;
        let (stats, pending_downstream) = self
            .finalize_full_sync_run(&mut task, cfg, &run_ctx, state)
            .await?;
        Ok((stats, pending_downstream, was_cancelled))
    }

    async fn execute_deferred_full_sync_mapping_meta_transfers(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        base_strm_root: &Path,
        task_strm_roots: &[PathBuf],
        snapshot: &FullSyncSnapshot,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        if ctx.dry_run || state.was_cancelled {
            return Ok(());
        }
        let (Some(ref drive), Some(ref acc)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) else {
            return Ok(());
        };

        let pending_meta_dls = std::mem::take(&mut state.pending_meta_dls);
        if !pending_meta_dls.is_empty() {
            if state.cached_read_pool.is_none() {
                state.cached_read_pool =
                    Some(self.resolve_drive_read_pool_cached(drive, acc).await);
            }
            let read_pool = state.cached_read_pool.as_ref().expect("cached read pool");
            let lock_roots = if !ctx.drive_lock_held && !task_strm_roots.is_empty() {
                Some(task_strm_roots)
            } else {
                None
            };
            let dl_outcome = self
                .run_staged_meta_downloads(
                    pending_meta_dls,
                    StagedMetaDownloadReq {
                        stage_parent: base_strm_root,
                        lock_roots,
                        drive_id: &drive.drive_id,
                        read_pool,
                        num_threads: task.num_threads,
                        meta_download_cap: task.meta_download_cap,
                        job_id: Some(ctx.task_job_id),
                        task_ctrl: Some(ctx.task_ctrl),
                    },
                )
                .await;
            state.was_cancelled |= dl_outcome.was_cancelled;
            state.stats.meta_downloaded += dl_outcome.downloaded;
            state.stats.errors.extend(dl_outcome.errors);
            state
                .downstream_events
                .extend(dl_outcome.events.into_iter().flatten());
        }

        let pending_overwrite_meta_ups = std::mem::take(&mut state.pending_overwrite_meta_ups);
        if !state.was_cancelled && !pending_overwrite_meta_ups.is_empty() {
            self.upload_pending_metadata_batch(
                task,
                MetaUploadBatchCfg {
                    drive,
                    acc,
                    meta_upload_streams: task.meta_upload_streams,
                    meta_upload_cap: task.meta_upload_cap,
                    drive_lock_held: ctx.drive_lock_held,
                    task_ctrl: ctx.task_ctrl,
                    empty_pool_error:
                        "元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）",
                    record_sample_actions: false,
                },
                pending_overwrite_meta_ups,
                &mut state.stats,
                Some(&mut state.was_cancelled),
            )
            .await?;
        }

        Ok(())
    }

    async fn execute_deferred_full_sync_local_meta_uploads(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        snapshot: &FullSyncSnapshot,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        if ctx.dry_run || state.was_cancelled {
            return Ok(());
        }
        let (Some(ref drive), Some(ref acc)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) else {
            return Ok(());
        };

        let pending_local_meta_ups = std::mem::take(&mut state.pending_local_meta_ups);
        if !state.was_cancelled && !pending_local_meta_ups.is_empty() {
            self.upload_pending_metadata_batch(
                task,
                MetaUploadBatchCfg {
                    drive,
                    acc,
                    meta_upload_streams: task.meta_upload_streams,
                    meta_upload_cap: task.meta_upload_cap,
                    drive_lock_held: ctx.drive_lock_held,
                    task_ctrl: ctx.task_ctrl,
                    empty_pool_error:
                        "本地新增元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）",
                    record_sample_actions: true,
                },
                pending_local_meta_ups,
                &mut state.stats,
                Some(&mut state.was_cancelled),
            )
            .await?;
        }

        Ok(())
    }

    fn full_sync_friendly_action(
        mode: SyncTriggerMode,
        dry_run: bool,
        mode_override: Option<&str>,
    ) -> &'static str {
        if dry_run {
            "全量演练 (Dry-Run)"
        } else if mode == SyncTriggerMode::FullLocal {
            "本地挂载扫描"
        } else if mode_override == Some("TreeRebuildReconcile") {
            "建树并发对账"
        } else {
            "全量目录树同步"
        }
    }

    fn setup_full_sync_job(
        &self,
        task: &SyncTask,
        friendly_action: &str,
        existing_job: Option<(String, Arc<JobControl>)>,
    ) -> (
        Option<super::lifecycle::ActiveJobGuard>,
        String,
        Arc<JobControl>,
    ) {
        if let Some((jid, ctrl)) = existing_job {
            return (None, jid, ctrl);
        }
        let g = self.begin_job(
            "task_sync",
            &task.id,
            &task.name,
            friendly_action,
            "正在准备扫描...",
        );
        let jid = g.id().to_string();
        let ctrl = g.control();
        (Some(g), jid, ctrl)
    }

    async fn load_full_sync_snapshot(
        &self,
        task: &SyncTask,
        mode: SyncTriggerMode,
        mappings: &[TaskFolderMapping],
        drive_lock_held: bool,
        window_overlay: Option<(&str, &StagedTreeOverlay)>,
        task_ctrl: &Arc<JobControl>,
    ) -> Result<FullSyncSnapshot> {
        let snap_lock = if !task.drive_id.is_empty() && !drive_lock_held {
            Some(self.lock_for_drive(&task.drive_id))
        } else {
            None
        };
        let _snap_guard = match snap_lock.as_deref() {
            Some(lock) => Some(lock_mutex_cancellable(lock, Some(task_ctrl)).await?),
            None => None,
        };
        let did = task.drive_id.clone();
        let is_full_local = mode == SyncTriggerMode::FullLocal;
        let mappings_for_snap = mappings.to_vec();
        let window_overlay_owned = window_overlay.map(|(tok, ov)| (tok.to_string(), ov.clone()));
        self.db
            .run_blocking(move |db| {
                Self::load_full_sync_snapshot_blocking(
                    &db,
                    &did,
                    is_full_local,
                    &mappings_for_snap,
                    window_overlay_owned.as_ref(),
                )
            })
            .await
    }

    fn load_full_sync_snapshot_blocking(
        db: &BlockingReadDb,
        did: &str,
        is_full_local: bool,
        mappings: &[TaskFolderMapping],
        window_overlay: Option<&(String, StagedTreeOverlay)>,
    ) -> Result<FullSyncSnapshot> {
        let maybe_drive = if !did.is_empty() {
            db.get_drive(did)?
        } else {
            None
        };
        let maybe_acc = if let Some(ref d) = maybe_drive {
            db.get_account(&d.account_id)?
        } else {
            None
        };
        let mut snapshot_start_page_token = None;
        let mut preloaded_subtrees: Vec<Option<PreloadedSubtree>> =
            Vec::with_capacity(mappings.len());
        if !is_full_local {
            let drive = maybe_drive
                .as_ref()
                .ok_or_else(|| anyhow!("该任务未绑定 Google 网盘"))?;
            let _acc = maybe_acc
                .as_ref()
                .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;
            if drive.total_nodes == 0 {
                bail!(
                    "网盘 '{}' 本地尚未建立目录树，请先执行全量拉取目录树",
                    drive.drive_name
                );
            }
            snapshot_start_page_token = Some(drive.start_page_token.clone());
            let active_overlay = window_overlay.and_then(|(exp_tok, ov)| {
                if drive.start_page_token == *exp_tok {
                    Some(ov)
                } else {
                    None
                }
            });
            for m in mappings {
                let root_folder_id =
                    Self::resolve_mapping_root_folder_id(db, drive, m, active_overlay)?;
                let items = if let Some(ov) = active_overlay {
                    ov.list_subtree_files_with_rel_path(db, &drive.drive_id, &root_folder_id)?
                } else {
                    db.list_subtree_files_with_rel_path(&drive.drive_id, &root_folder_id)?
                };
                preloaded_subtrees.push(Some(PreloadedSubtree {
                    root_folder_id,
                    items,
                }));
            }
        }
        Ok(FullSyncSnapshot {
            maybe_drive,
            maybe_acc,
            snapshot_start_page_token,
            preloaded_subtrees,
        })
    }

    /// Re-verifies `gd_drives.start_page_token` after re-acquiring `strm_dir_locks` following
    /// deferred metadata transfers. Preserves strict `strm_dir_locks -> drive_locks` ordering and
    /// reads only local SQLite state to rebuild expected STRM/metadata sets on token drift.
    async fn refresh_expected_sets_if_token_drifted(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        base_strm_root: &Path,
        mappings: &[TaskFolderMapping],
        snapshot: &mut FullSyncSnapshot,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        if ctx.drive_lock_held || task.drive_id.is_empty() {
            return Ok(());
        }
        let Some(snapshot_token) = snapshot.snapshot_start_page_token.clone() else {
            return Ok(());
        };

        let drive_lock = self.lock_for_drive(&task.drive_id);
        let refreshed = {
            let _drive_guard = match lock_mutex_cancellable(&drive_lock, Some(ctx.task_ctrl)).await
            {
                Ok(guard) => guard,
                Err(_) if ctx.task_ctrl.is_cancelled() => {
                    state.was_cancelled = true;
                    return Ok(());
                }
                Err(e) => return Err(e),
            };
            let did = task.drive_id.clone();
            let snap_tok = snapshot_token.clone();
            let mappings_owned = mappings.to_vec();
            self.db
                .run_blocking(move |db| {
                    Self::reload_subtrees_on_token_drift_blocking(
                        &db,
                        &did,
                        &snap_tok,
                        &mappings_owned,
                    )
                })
                .await?
        };

        let Some((current_drive, reloaded_subtrees)) = refreshed else {
            return Ok(());
        };

        let new_token = current_drive.start_page_token.clone();
        tracing::info!(
            task_id = %task.id,
            drive_id = %current_drive.drive_id,
            snapshot_token = %snapshot_token,
            current_token = %new_token,
            "Drive start_page_token drifted during full sync metadata transfer; rebuilding expected path sets from SQLite"
        );

        let base_root_owned = base_strm_root.to_path_buf();
        let mappings_owned = mappings.to_vec();
        let rules_owned = ctx.rules.clone();
        let skip_bdmv = task.skip_bdmv_fragments;
        let ctrl_owned = ctx.task_ctrl.clone();
        let rebuilt = tokio::task::spawn_blocking(move || {
            Self::rebuild_expected_sets_blocking(
                &base_root_owned,
                &mappings_owned,
                &reloaded_subtrees,
                &rules_owned,
                skip_bdmv,
                &ctrl_owned,
            )
        })
        .await
        .map_err(|e| anyhow!("重建期望路径集合任务异常: {}", e))??;

        if rebuilt.cancelled {
            state.was_cancelled = true;
            return Ok(());
        }

        state.expected_strm_paths = rebuilt.expected_strm_paths;
        state.expected_meta_paths = rebuilt.expected_meta_paths;
        for (cloud_dir, folder_id) in rebuilt.folder_id_entries {
            state.folder_id_cache.entry(cloud_dir).or_insert(folder_id);
        }
        snapshot.snapshot_start_page_token = Some(new_token);
        snapshot.maybe_drive = Some(current_drive);
        Ok(())
    }

    fn reload_subtrees_on_token_drift_blocking(
        db: &BlockingReadDb,
        did: &str,
        snapshot_token: &str,
        mappings: &[TaskFolderMapping],
    ) -> Result<Option<(DriveRecord, Vec<PreloadedSubtree>)>> {
        let Some(current_drive) = db.get_drive(did)? else {
            return Ok(None);
        };
        if current_drive.start_page_token == snapshot_token {
            return Ok(None);
        }
        if current_drive.total_nodes == 0 {
            bail!(
                "网盘 '{}' 本地目录树已被清空，已中止孤儿清理以防止误删",
                current_drive.drive_name
            );
        }
        let mut subtrees = Vec::with_capacity(mappings.len());
        for m in mappings {
            let root_folder_id = Self::resolve_mapping_root_folder_id(db, &current_drive, m, None)?;
            let items =
                db.list_subtree_files_with_rel_path(&current_drive.drive_id, &root_folder_id)?;
            subtrees.push(PreloadedSubtree {
                root_folder_id,
                items,
            });
        }
        Ok(Some((current_drive, subtrees)))
    }

    fn rebuild_expected_sets_blocking(
        base_strm_root: &Path,
        mappings: &[TaskFolderMapping],
        subtrees: &[PreloadedSubtree],
        rules: &FullSyncRules,
        skip_bdmv_fragments: bool,
        ctrl: &JobControl,
    ) -> Result<RebuiltExpectedSets> {
        let mut expected_strm_paths = PathLookupSet::new();
        let mut expected_meta_paths = PathLookupSet::new();
        let mut folder_id_entries: HashMap<String, Option<String>> = HashMap::new();
        let mut cancelled = false;

        for (m, preloaded) in mappings.iter().zip(subtrees.iter()) {
            if ctrl.is_cancelled() {
                cancelled = true;
                break;
            }
            let m_strm_root = Self::resolve_mapping_strm_root(base_strm_root, &m.strm_sub_dir);
            let mut strm_validator = ScopedRootValidator::new(&m_strm_root)?;
            Self::populate_folder_id_cache(&mut folder_id_entries, &m.cloud_path, preloaded);

            for (node, rel_path) in &preloaded.items {
                if ctrl.is_cancelled() {
                    cancelled = true;
                    break;
                }
                if node.is_dir
                    || is_excluded_by_keywords(rel_path, &rules.exclude_kws)
                    || (skip_bdmv_fragments && is_bdmv_or_dvd_fragment(rel_path))
                {
                    continue;
                }
                let ext = file_ext_lower(&node.name);
                if rules.strm_exts.contains(&ext) {
                    if node.size > 0 && node.size < rules.min_bytes {
                        continue;
                    }
                    if let Ok(sp) = strm_validator.target_strm_path(rel_path) {
                        expected_strm_paths.insert(sp);
                    }
                } else if rules.meta_exts.contains(&ext) {
                    if let Ok(dst_meta) = Self::join_rel(&m_strm_root, rel_path) {
                        expected_meta_paths.insert(dst_meta);
                    }
                }
            }
            if cancelled {
                break;
            }
        }

        Ok(RebuiltExpectedSets {
            expected_strm_paths,
            expected_meta_paths,
            folder_id_entries,
            cancelled,
        })
    }

    fn resolve_mapping_root_folder_id(
        db: &BlockingReadDb,
        drive: &DriveRecord,
        m: &TaskFolderMapping,
        active_overlay: Option<&StagedTreeOverlay>,
    ) -> Result<String> {
        if !m.cloud_folder_id.trim().is_empty() {
            return Ok(m.cloud_folder_id.trim().to_string());
        }
        let found = if let Some(ov) = active_overlay {
            ov.find_folder_id_by_path(db, &drive.drive_id, &m.cloud_path)?
        } else {
            db.find_folder_id_by_path(&drive.drive_id, &m.cloud_path)?
        };
        found.ok_or_else(|| {
            anyhow!(
                "在网盘 '{}' 目录树中未找到路径 '{}'",
                drive.drive_name,
                m.cloud_path
            )
        })
    }

    async fn reconcile_full_sync_mappings(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        base_strm_root: &Path,
        mappings: &[TaskFolderMapping],
        snapshot: &mut FullSyncSnapshot,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        let drive_name_str = snapshot
            .maybe_drive
            .as_ref()
            .map(|d| d.drive_name.as_str())
            .unwrap_or("");

        for (m_idx, m) in mappings.iter().enumerate() {
            if ctx.task_ctrl.is_cancelled() {
                state.was_cancelled = true;
                break;
            }
            let m_strm_root = Self::resolve_mapping_strm_root(base_strm_root, &m.strm_sub_dir);
            if !ctx.dry_run {
                let root_to_create = m_strm_root.clone();
                tokio::task::spawn_blocking(move || {
                    crate::path_utils::create_dir_all_inheriting_perms(&root_to_create)
                })
                .await
                .map_err(|e| anyhow!("创建输出目录任务异常: {}", e))??;
            }
            if !state.scanned_roots.iter().any(|(r, _)| r == &m_strm_root) {
                state
                    .scanned_roots
                    .push((m_strm_root.clone(), m.cloud_path.clone()));
            }

            let mut scoped_task = task.clone();
            scoped_task.local_mount_root =
                Self::resolve_mapping_mount_root(task, drive_name_str, m);

            if ctx.mode == SyncTriggerMode::FullLocal {
                self.run_full_local_mapping_scan(task, &scoped_task, &m_strm_root, ctx, state)
                    .await?;
            } else {
                let drive = snapshot
                    .maybe_drive
                    .as_ref()
                    .ok_or_else(|| anyhow!("该任务未绑定 Google 网盘"))?;
                let _acc = snapshot
                    .maybe_acc
                    .as_ref()
                    .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;
                let preloaded = snapshot
                    .preloaded_subtrees
                    .get_mut(m_idx)
                    .and_then(|slot| slot.take())
                    .ok_or_else(|| anyhow!("目录树快照缺失"))?;
                let target = TreeMappingTarget {
                    drive,
                    mapping: m,
                    m_strm_root: &m_strm_root,
                };
                self.run_full_tree_mapping_reconcile(&scoped_task, &target, preloaded, ctx, state)
                    .await?;
            }
        }
        Ok(())
    }

    async fn run_full_local_mapping_scan(
        &self,
        task: &SyncTask,
        scoped_task: &SyncTask,
        m_strm_root: &Path,
        ctx: &FullSyncRunCtx<'_>,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        let mount_root_str = scoped_task.local_mount_root.trim().to_string();
        if mount_root_str.is_empty() {
            bail!(
                "本地扫描模式要求有效的挂载源目录，当前 '{}' 不存在",
                scoped_task.local_mount_root
            );
        }
        let mount_root = PathBuf::from(&mount_root_str);
        self.update_job_progress(
            ctx.task_job_id,
            format!("正在扫描本地目录 {}...", mount_root.display()),
            state.scanned_entries_total,
            None,
        );

        let scan_ctx = LocalScanCtx {
            coord: self.clone(),
            ctrl: ctx.task_ctrl.clone(),
            job_id: ctx.task_job_id.to_string(),
            task_name: task.name.clone(),
            scoped_task: scoped_task.clone(),
            mount_root,
            m_strm_root: m_strm_root.to_path_buf(),
            rules: ctx.rules.clone(),
            dry_run: ctx.dry_run,
            skip_empty_history: ctx.skip_empty_history,
            cur_scanned: state.scanned_entries_total,
            cur_last_report: state.last_progress_report,
            base_strm_created: state.stats.strm_created,
            sample_room: super::MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len()),
        };

        let scan_res =
            tokio::task::spawn_blocking(move || Self::scan_full_local_blocking(scan_ctx))
                .await
                .map_err(|e| anyhow!("本地扫描任务异常: {}", e))??;

        state.was_cancelled = scan_res.was_cancelled;
        state.scanned_entries_total = scan_res.scanned_entries_total;
        state.last_progress_report = scan_res.last_progress_report;
        state.stats.strm_created += scan_res.strm_created;
        state.stats.strm_updated += scan_res.strm_updated;
        state.stats.meta_downloaded += scan_res.meta_downloaded;
        state.stats.meta_oversize_skipped += scan_res.meta_oversize_skipped;
        let oversize_room = 200usize.saturating_sub(state.stats.oversized_meta_items.len());
        state.stats.oversized_meta_items.extend(
            scan_res
                .oversized_meta_items
                .into_iter()
                .take(oversize_room),
        );
        let pending_room = 200usize.saturating_sub(state.pending_oversized_meta.len());
        state.pending_oversized_meta.extend(
            scan_res
                .pending_oversized_meta
                .into_iter()
                .take(pending_room),
        );
        state.stats.sample_actions.extend(scan_res.sample_actions);
        state.stats.errors.extend(scan_res.errors);
        state.downstream_events.extend(scan_res.downstream_events);
        state
            .expected_strm_paths
            .extend_from(scan_res.expected_strm_paths);
        state
            .expected_meta_paths
            .extend_from(scan_res.expected_meta_paths);
        Ok(())
    }

    fn scan_full_local_blocking(mut ctx: LocalScanCtx) -> Result<FullLocalScanOutcome> {
        let mount_root_str = ctx.scoped_task.local_mount_root.trim();
        let policy = crate::path_confinement::LocalConfinementPolicy::from_coordinator(&ctx.coord);
        crate::path_confinement::validate_local_root_with_policy(&policy, mount_root_str, true)?;
        let mut strm_validator = ScopedRootValidator::new(&ctx.m_strm_root)?;
        let mut local_cancelled = false;
        let mut local_strm_created = 0usize;
        let mut local_strm_updated = 0usize;
        let mut local_meta_downloaded = 0usize;
        let mut local_meta_oversize_skipped = 0usize;
        let mut local_oversized_meta_items: Vec<OversizedMetaSummary> = Vec::new();
        let mut local_pending_oversized_meta: Vec<PendingOversizedMetaItem> = Vec::new();
        let mut local_sample_actions: Vec<String> = Vec::new();
        let mut local_errors: Vec<String> = Vec::new();
        let mut local_downstream_events: Vec<DownstreamChangeEvent> = Vec::new();
        let mut local_expected_strm_paths = PathLookupSet::new();
        let mut local_expected_meta_paths = PathLookupSet::new();

        for entry in WalkDir::new(&ctx.mount_root).into_iter().flatten() {
            if ctx.ctrl.is_cancelled() {
                local_cancelled = true;
                break;
            }
            ctx.cur_scanned += 1;
            if ctx.cur_scanned.is_multiple_of(250)
                || ctx.cur_last_report.elapsed() >= Duration::from_secs(3)
            {
                ctx.cur_last_report = Instant::now();
                let phase_msg = format!(
                    "已扫描 {} 项（新建 {} STRM）",
                    ctx.cur_scanned,
                    ctx.base_strm_created + local_strm_created
                );
                ctx.coord.update_job_progress(
                    &ctx.job_id,
                    phase_msg.clone(),
                    ctx.cur_scanned,
                    None,
                );
                if !ctx.skip_empty_history {
                    ctx.coord.emit_log(
                        "INFO",
                        "TaskSync",
                        format!("任务 '{}' 本地扫描进度：{}", ctx.task_name, phase_msg),
                    );
                }
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let full_src = entry.path();
            let Ok(rel_os) = full_src.strip_prefix(&ctx.mount_root) else {
                continue;
            };
            let rel_path = rel_os.to_string_lossy().replace('\\', "/");
            if is_excluded_by_keywords(&rel_path, &ctx.rules.exclude_kws)
                || (ctx.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
            {
                continue;
            }
            let fname = entry.file_name().to_string_lossy();
            let ext = file_ext_lower(&fname);
            let fsize = entry.metadata().map(|md| md.len() as i64).unwrap_or(0);

            if ctx.rules.strm_exts.contains(&ext) {
                if fsize > 0 && fsize < ctx.rules.min_bytes {
                    continue;
                }
                let sp = match strm_validator.target_strm_path(&rel_path) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe STRM path in local full sync");
                        local_errors.push(format!("{}: {}", rel_path, e));
                        continue;
                    }
                };
                local_expected_strm_paths.insert(&sp);
                let link =
                    build_strm_content(&ctx.scoped_task, &full_src.to_string_lossy(), &rel_path);
                match write_strm_if_changed(
                    &sp,
                    &link,
                    ctx.scoped_task.force_overwrite_strm,
                    ctx.dry_run,
                )? {
                    StrmWriteOutcome::Created => {
                        local_strm_created += 1;
                        if local_sample_actions.len() < ctx.sample_room {
                            local_sample_actions.push(format!("[+STRM] {}", rel_path));
                        }
                        local_downstream_events.push(DownstreamChangeEvent {
                            action: "create".into(),
                            media_kind: "strm".into(),
                            is_dir: false,
                            cloud_rel_path: rel_path,
                            local_path: sp.to_string_lossy().to_string(),
                            file_size: fsize,
                        });
                    }
                    StrmWriteOutcome::Updated => {
                        local_strm_updated += 1;
                        if local_sample_actions.len() < ctx.sample_room {
                            local_sample_actions.push(format!("[~STRM] {}", rel_path));
                        }
                    }
                    StrmWriteOutcome::Unchanged => {}
                }
            } else if ctx.rules.meta_exts.contains(&ext) {
                let copied = Self::reconcile_full_local_meta_file(
                    &ctx,
                    &rel_path,
                    &entry,
                    fsize,
                    &mut local_expected_meta_paths,
                    &mut local_meta_oversize_skipped,
                    &mut local_oversized_meta_items,
                    &mut local_pending_oversized_meta,
                    &mut local_sample_actions,
                    &mut local_errors,
                )?;
                if copied {
                    local_meta_downloaded += 1;
                }
            }
        }

        Ok(FullLocalScanOutcome {
            was_cancelled: local_cancelled,
            scanned_entries_total: ctx.cur_scanned,
            last_progress_report: ctx.cur_last_report,
            strm_created: local_strm_created,
            strm_updated: local_strm_updated,
            meta_downloaded: local_meta_downloaded,
            meta_oversize_skipped: local_meta_oversize_skipped,
            oversized_meta_items: local_oversized_meta_items,
            pending_oversized_meta: local_pending_oversized_meta,
            sample_actions: local_sample_actions,
            errors: local_errors,
            downstream_events: local_downstream_events,
            expected_strm_paths: local_expected_strm_paths,
            expected_meta_paths: local_expected_meta_paths,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn reconcile_full_local_meta_file(
        ctx: &LocalScanCtx,
        rel_path: &str,
        entry: &walkdir::DirEntry,
        fsize: i64,
        expected_meta_paths: &mut PathLookupSet,
        meta_oversize_skipped: &mut usize,
        oversized_meta_items: &mut Vec<OversizedMetaSummary>,
        pending_oversized_meta: &mut Vec<PendingOversizedMetaItem>,
        sample_actions: &mut Vec<String>,
        errors: &mut Vec<String>,
    ) -> Result<bool> {
        let dst_meta = match Self::join_rel(&ctx.m_strm_root, rel_path) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe metadata path in local full sync");
                errors.push(format!("{}: {}", rel_path, e));
                return Ok(false);
            }
        };
        expected_meta_paths.insert(&dst_meta);
        let dst_exists = dst_meta.exists();
        let same =
            dst_exists && dst_meta.metadata().map(|md| md.len() as i64).unwrap_or(-1) == fsize;
        let src_mtime = entry
            .metadata()
            .ok()
            .and_then(|md| md.modified().ok())
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let dst_mtime = dst_meta
            .metadata()
            .and_then(|md| md.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);

        let dec = evaluate_alive_metadata(
            &ctx.scoped_task,
            AliveMetaInput {
                cloud_exists: true,
                local_exists: dst_exists,
                same_content: same,
                cloud_mtime: src_mtime,
                local_mtime: dst_mtime,
                cloud_explicitly_deleted_event: false,
                allowed_for_upload: false,
            },
        );
        if matches!(
            dec,
            AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud
        ) {
            if let Some(max_bytes) = ctx.rules.max_meta_bytes {
                if fsize > max_bytes {
                    if !ctx.dry_run {
                        crate::metrics::record_oversized_meta_skipped("full", "local_mount");
                        tracing::warn!(
                            task_id = %ctx.scoped_task.id,
                            rel_path = %rel_path,
                            file_size = fsize,
                            limit_mb = ctx.scoped_task.max_meta_size_mb,
                            mode = "full",
                            source = "local_mount",
                            "Skipped oversized metadata file"
                        );
                    }
                    *meta_oversize_skipped += 1;
                    if oversized_meta_items.len() < 200 {
                        oversized_meta_items.push(OversizedMetaSummary {
                            rel_path: rel_path.to_string(),
                            file_size: fsize,
                            limit_mb: ctx.scoped_task.max_meta_size_mb,
                        });
                    }
                    if sample_actions.len() < ctx.sample_room {
                        let size_mb = fsize as f64 / (1024.0 * 1024.0);
                        sample_actions.push(format!(
                            "[跳过超大元数据] {} ({:.1} MB > {} MB)",
                            rel_path, size_mb, ctx.scoped_task.max_meta_size_mb
                        ));
                    }
                    if !ctx.dry_run
                        && ctx.scoped_task.oversized_meta_approval_enabled
                        && pending_oversized_meta.len() < 200
                    {
                        pending_oversized_meta.push(PendingOversizedMetaItem {
                            item_key: build_full_local_oversized_meta_item_key(
                                &ctx.scoped_task.local_mount_root,
                                rel_path,
                            ),
                            drive_id: ctx.scoped_task.drive_id.clone(),
                            file_id: String::new(),
                            rel_path: rel_path.to_string(),
                            full_cloud_path: rel_path.to_string(),
                            dst_path: dst_meta.to_string_lossy().to_string(),
                            local_mount_root: ctx.scoped_task.local_mount_root.clone(),
                            use_local_mount: true,
                            file_size: fsize,
                            limit_mb: ctx.scoped_task.max_meta_size_mb,
                        });
                    }
                    return Ok(false);
                }
            }
            if !ctx.dry_run {
                crate::path_utils::atomic_copy_file(entry.path(), &dst_meta, None)?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn build_subtree_duplicate_index(
        subtree_items: &[(CloudNode, String)],
    ) -> SubtreeDuplicateIndex {
        enum GroupSlot {
            Single(String, String),
            Multi(Vec<(String, String)>),
        }
        fn insert_slot(
            map: &mut HashMap<(String, String), GroupSlot>,
            key: (String, String),
            id: String,
            rp: String,
        ) {
            match map.entry(key) {
                std::collections::hash_map::Entry::Vacant(v) => {
                    v.insert(GroupSlot::Single(id, rp));
                }
                std::collections::hash_map::Entry::Occupied(mut o) => match o.get_mut() {
                    GroupSlot::Multi(vec) => vec.push((id, rp)),
                    GroupSlot::Single(prev_id, prev_rp) => {
                        let first = (std::mem::take(prev_id), std::mem::take(prev_rp));
                        *o.get_mut() = GroupSlot::Multi(vec![first, (id, rp)]);
                    }
                },
            }
        }
        let mut parent_of: HashMap<String, String> = HashMap::with_capacity(subtree_items.len());
        let mut dir_groups: HashMap<(String, String), GroupSlot> = HashMap::new();
        let mut file_groups: HashMap<(String, String), GroupSlot> = HashMap::new();
        for (n, rp) in subtree_items {
            parent_of.insert(n.id.clone(), n.parent_id.clone());
            let key = (
                n.parent_id.clone(),
                Database::sanitize_drive_segment(&n.name),
            );
            if n.is_dir {
                insert_slot(&mut dir_groups, key, n.id.clone(), rp.clone());
            } else {
                insert_slot(&mut file_groups, key, n.id.clone(), rp.clone());
            }
        }
        let mut dup_dir_by_id: HashMap<String, (String, usize)> = HashMap::new();
        for slot in dir_groups.into_values() {
            if let GroupSlot::Multi(entries) = slot {
                let cnt = entries.len();
                for (id, rp) in entries {
                    dup_dir_by_id.insert(id, (rp, cnt));
                }
            }
        }
        let mut dup_file_by_id: HashMap<String, (String, usize)> = HashMap::new();
        for slot in file_groups.into_values() {
            if let GroupSlot::Multi(entries) = slot {
                let cnt = entries.len();
                for (id, rp) in entries {
                    dup_file_by_id.insert(id, (rp, cnt));
                }
            }
        }
        SubtreeDuplicateIndex {
            parent_of,
            dup_dir_by_id,
            dup_file_by_id,
        }
    }

    async fn run_full_tree_mapping_reconcile(
        &self,
        scoped_task: &SyncTask,
        target: &TreeMappingTarget<'_>,
        preloaded: PreloadedSubtree,
        ctx: &FullSyncRunCtx<'_>,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        let monitor_prefix =
            Self::normalize_monitor_prefix(&target.drive.drive_name, &target.mapping.cloud_path);
        let subtree_total = preloaded.items.len();
        self.update_job_progress(
            ctx.task_job_id,
            format!("正在对账 {} 个目录树节点...", subtree_total),
            0,
            Some(subtree_total),
        );

        let mapping_cloud_path = target.mapping.cloud_path.clone();
        let tree_ctx = TreeReconcileCtx {
            coord: self.clone(),
            ctrl: ctx.task_ctrl.clone(),
            job_id: ctx.task_job_id.to_string(),
            scoped_task: scoped_task.clone(),
            m_strm_root: target.m_strm_root.to_path_buf(),
            monitor_prefix,
            root_folder_id: preloaded.root_folder_id.clone(),
            rules: ctx.rules.clone(),
            dry_run: ctx.dry_run,
            duplicate_policy: ctx.duplicate_policy,
            base_strm_created: state.stats.strm_created,
            sample_room: super::MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len()),
            conflict_room: 200usize.saturating_sub(state.stats.duplicate_conflicts.len()),
        };
        let exp_strms_bg = std::mem::take(&mut state.expected_strm_paths);
        let exp_metas_bg = std::mem::take(&mut state.expected_meta_paths);
        let upload_preload_budget = state.upload_preload_budget;

        let (reconcile, folder_id_entries) = tokio::task::spawn_blocking(move || {
            let dup_index = Self::build_subtree_duplicate_index(&preloaded.items);
            let mut folder_id_entries: HashMap<String, Option<String>> = HashMap::new();
            Self::populate_folder_id_cache(&mut folder_id_entries, &mapping_cloud_path, &preloaded);
            let outcome = Self::reconcile_full_tree_blocking(
                tree_ctx,
                preloaded.items,
                dup_index,
                exp_strms_bg,
                exp_metas_bg,
                upload_preload_budget,
            )?;
            Ok::<_, anyhow::Error>((outcome, folder_id_entries))
        })
        .await
        .map_err(|e| anyhow!("目录树对账任务异常: {}", e))??;

        for (cloud_dir, folder_id) in folder_id_entries {
            state.folder_id_cache.entry(cloud_dir).or_insert(folder_id);
        }

        state.was_cancelled = reconcile.was_cancelled;
        state.stats.strm_created += reconcile.strm_created;
        state.stats.strm_updated += reconcile.strm_updated;
        state.stats.meta_downloaded += reconcile.meta_downloaded;
        state.stats.meta_uploaded += reconcile.meta_uploaded;
        state.stats.meta_oversize_skipped += reconcile.meta_oversize_skipped;
        state.stats.duplicate_conflicts_skipped += reconcile.duplicate_conflicts_skipped;
        state
            .stats
            .duplicate_conflicts
            .extend(reconcile.duplicate_conflicts);
        let oversize_room = 200usize.saturating_sub(state.stats.oversized_meta_items.len());
        state.stats.oversized_meta_items.extend(
            reconcile
                .oversized_meta_items
                .into_iter()
                .take(oversize_room),
        );
        state.stats.sample_actions.extend(reconcile.sample_actions);
        state.stats.errors.extend(reconcile.errors);
        state.downstream_events.extend(reconcile.downstream_events);
        state.expected_strm_paths = reconcile.expected_strm_paths;
        state.expected_meta_paths = reconcile.expected_meta_paths;
        state.pending_meta_dls.extend(reconcile.pending_meta_dls);
        let pending_room = 200usize.saturating_sub(state.pending_oversized_meta.len());
        state.pending_oversized_meta.extend(
            reconcile
                .pending_oversized_meta
                .into_iter()
                .take(pending_room),
        );
        state
            .pending_overwrite_meta_ups
            .extend(reconcile.pending_meta_ups);
        state.upload_preload_budget = reconcile.upload_preload_budget;
        Ok(())
    }

    fn reconcile_full_tree_blocking(
        ctx: TreeReconcileCtx,
        subtree_items: Vec<(CloudNode, String)>,
        dup_index: SubtreeDuplicateIndex,
        exp_strms: PathLookupSet,
        exp_metas: PathLookupSet,
        upload_preload_budget: UploadPreloadBudget,
    ) -> Result<FullTreeReconcileOutcome> {
        let subtree_total = subtree_items.len();
        let mut strm_validator = ScopedRootValidator::new(&ctx.m_strm_root)?;
        let mut out = FullTreeReconcileOutcome {
            was_cancelled: false,
            strm_created: 0,
            strm_updated: 0,
            meta_downloaded: 0,
            meta_uploaded: 0,
            meta_oversize_skipped: 0,
            duplicate_conflicts_skipped: 0,
            duplicate_conflicts: Vec::new(),
            oversized_meta_items: Vec::new(),
            sample_actions: Vec::new(),
            errors: Vec::new(),
            downstream_events: Vec::new(),
            expected_strm_paths: exp_strms,
            expected_meta_paths: exp_metas,
            pending_meta_dls: Vec::new(),
            pending_oversized_meta: Vec::new(),
            pending_meta_ups: Vec::new(),
            upload_preload_budget,
        };

        for (idx, (node, rel_path)) in subtree_items.into_iter().enumerate() {
            if ctx.ctrl.is_cancelled() {
                out.was_cancelled = true;
                break;
            }
            if (idx + 1).is_multiple_of(300) {
                ctx.coord.update_job_progress(
                    &ctx.job_id,
                    format!(
                        "已对账 {}/{} 个节点（新建 {} STRM）",
                        idx + 1,
                        subtree_total,
                        ctx.base_strm_created + out.strm_created
                    ),
                    idx + 1,
                    Some(subtree_total),
                );
            }
            if node.is_dir
                || is_excluded_by_keywords(&rel_path, &ctx.rules.exclude_kws)
                || (ctx.scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
            {
                continue;
            }
            let full_cp = format!("{}/{}", ctx.monitor_prefix.trim_end_matches('/'), rel_path);
            let ext = file_ext_lower(&node.name);
            if ctx.rules.strm_exts.contains(&ext) {
                if node.size > 0 && node.size < ctx.rules.min_bytes {
                    continue;
                }
                let sp = match strm_validator.target_strm_path(&rel_path) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe STRM path in cloud full sync");
                        out.errors.push(format!("{}: {}", rel_path, e));
                        continue;
                    }
                };
                if !out.expected_strm_paths.insert(&sp) {
                    continue;
                }
                if Self::should_skip_duplicate_conflict(
                    &ctx, &node, &rel_path, &sp, &dup_index, &mut out,
                ) {
                    out.duplicate_conflicts_skipped += 1;
                    continue;
                }
                let link = build_strm_content(&ctx.scoped_task, &full_cp, &rel_path);
                match write_strm_if_changed(
                    &sp,
                    &link,
                    ctx.scoped_task.force_overwrite_strm,
                    ctx.dry_run,
                )? {
                    StrmWriteOutcome::Created => {
                        out.strm_created += 1;
                        if out.sample_actions.len() < ctx.sample_room {
                            out.sample_actions.push(format!("[+STRM] {}", rel_path));
                        }
                        out.downstream_events.push(DownstreamChangeEvent {
                            action: "create".into(),
                            media_kind: "strm".into(),
                            is_dir: false,
                            cloud_rel_path: full_cp,
                            local_path: sp.to_string_lossy().to_string(),
                            file_size: node.size,
                        });
                    }
                    StrmWriteOutcome::Updated => {
                        out.strm_updated += 1;
                        if out.sample_actions.len() < ctx.sample_room {
                            out.sample_actions.push(format!("[~STRM] {}", rel_path));
                        }
                    }
                    StrmWriteOutcome::Unchanged => {}
                }
            } else if ctx.rules.meta_exts.contains(&ext) {
                Self::reconcile_full_tree_meta_item(&ctx, node, full_cp, rel_path, &ext, &mut out);
            }
        }

        Ok(out)
    }

    fn should_skip_duplicate_conflict(
        ctx: &TreeReconcileCtx,
        node: &CloudNode,
        rel_path: &str,
        sp: &Path,
        dup_index: &SubtreeDuplicateIndex,
        out: &mut FullTreeReconcileOutcome,
    ) -> bool {
        let mut dup_reason: Option<(&'static str, String, usize)> = None;
        let mut cur_parent = node.parent_id.as_str();
        let mut hop_guard = 0usize;
        while !cur_parent.is_empty() && cur_parent != ctx.root_folder_id && hop_guard < 64 {
            hop_guard += 1;
            if let Some((dir_rel, cnt)) = dup_index.dup_dir_by_id.get(cur_parent) {
                dup_reason = Some(("duplicate_dir", dir_rel.clone(), *cnt));
            }
            match dup_index.parent_of.get(cur_parent) {
                Some(next_p) => cur_parent = next_p.as_str(),
                None => break,
            }
        }
        if dup_reason.is_none() {
            if let Some((file_rel, cnt)) = dup_index.dup_file_by_id.get(&node.id) {
                dup_reason = Some(("duplicate_file", file_rel.clone(), *cnt));
            }
        }
        let Some((kind, target, count)) = dup_reason else {
            return false;
        };
        if sp.exists() {
            return false;
        }
        let skipped = ctx.duplicate_policy == DuplicateStrmPolicy::Skip;
        if out.duplicate_conflicts.len() < ctx.conflict_room {
            out.duplicate_conflicts.push(DuplicateStrmConflict {
                rel_path: rel_path.to_string(),
                conflict_kind: kind.to_string(),
                conflict_target: target,
                duplicate_count: count,
                skipped,
            });
        }
        if skipped && out.sample_actions.len() < ctx.sample_room {
            out.sample_actions
                .push(format!("[跳过重名冲突] {}", rel_path));
        }
        skipped
    }

    fn reconcile_full_tree_meta_item(
        ctx: &TreeReconcileCtx,
        node: CloudNode,
        full_cp: String,
        rel_path: String,
        ext: &str,
        out: &mut FullTreeReconcileOutcome,
    ) {
        let dst_meta = match Self::join_rel(&ctx.m_strm_root, &rel_path) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe metadata path in cloud full sync");
                out.errors.push(format!("{}: {}", rel_path, e));
                return;
            }
        };
        if !out.expected_meta_paths.insert(&dst_meta) {
            return;
        }
        let can_upload = ctx.rules.upload_exts.contains(ext) && !is_stream_tech_cache(&node.name);
        let dec = evaluate_cloud_alive_metadata(
            &ctx.scoped_task,
            CloudAliveMetaInput {
                local_path: &dst_meta,
                cloud_size: node.size,
                cloud_md5: &node.md5_checksum,
                cloud_mtime: node.modified_time,
                allowed_for_upload: can_upload,
            },
        );
        match dec {
            AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud => {
                if let Some(max_bytes) = ctx.rules.max_meta_bytes {
                    if node.size > max_bytes {
                        let use_local_mount = ctx.scoped_task.meta_download_source
                            == MetaDownloadSource::LocalMount
                            && !ctx.scoped_task.local_mount_root.trim().is_empty();
                        if !ctx.dry_run {
                            let source = if use_local_mount {
                                "local_mount"
                            } else {
                                "cloud"
                            };
                            crate::metrics::record_oversized_meta_skipped("full", source);
                            tracing::warn!(
                                task_id = %ctx.scoped_task.id,
                                rel_path = %rel_path,
                                file_id = %node.id,
                                file_size = node.size,
                                limit_mb = ctx.scoped_task.max_meta_size_mb,
                                mode = "full",
                                source = source,
                                "Skipped oversized metadata file"
                            );
                        }
                        out.meta_oversize_skipped += 1;
                        if out.oversized_meta_items.len() < 200 {
                            out.oversized_meta_items.push(OversizedMetaSummary {
                                rel_path: rel_path.clone(),
                                file_size: node.size,
                                limit_mb: ctx.scoped_task.max_meta_size_mb,
                            });
                        }
                        if out.sample_actions.len() < ctx.sample_room {
                            let size_mb = node.size as f64 / (1024.0 * 1024.0);
                            out.sample_actions.push(format!(
                                "[跳过超大元数据] {} ({:.1} MB > {} MB)",
                                rel_path, size_mb, ctx.scoped_task.max_meta_size_mb
                            ));
                        }
                        if !ctx.dry_run
                            && ctx.scoped_task.oversized_meta_approval_enabled
                            && out.pending_oversized_meta.len() < 200
                        {
                            out.pending_oversized_meta.push(PendingOversizedMetaItem {
                                item_key: if !node.id.is_empty() {
                                    node.id.clone()
                                } else {
                                    rel_path.clone()
                                },
                                drive_id: node.drive_id.clone(),
                                file_id: node.id.clone(),
                                rel_path,
                                full_cloud_path: full_cp,
                                dst_path: dst_meta.to_string_lossy().to_string(),
                                local_mount_root: ctx.scoped_task.local_mount_root.clone(),
                                use_local_mount,
                                file_size: node.size,
                                limit_mb: ctx.scoped_task.max_meta_size_mb,
                            });
                        }
                        return;
                    }
                }
                if ctx.dry_run {
                    out.meta_downloaded += 1;
                    if out.sample_actions.len() < ctx.sample_room {
                        out.sample_actions.push(format!("[+元数据] {}", rel_path));
                    }
                } else {
                    let use_local_mount = ctx.scoped_task.meta_download_source
                        == MetaDownloadSource::LocalMount
                        && !ctx.scoped_task.local_mount_root.trim().is_empty();
                    out.pending_meta_dls.push(PendingMetaDl {
                        node,
                        full_cp,
                        rel_path,
                        dst: dst_meta,
                        local_mount_root: ctx.scoped_task.local_mount_root.clone(),
                        use_local_mount,
                        is_overwrite: dec == AliveMetaDecision::OverwriteLocalFromCloud,
                        require_existing_parent: false,
                    });
                }
            }
            AliveMetaDecision::UploadOverwriteToCloud => {
                if ctx.dry_run {
                    out.meta_uploaded += 1;
                } else {
                    let preloaded_bytes = out.upload_preload_budget.try_preload_file(&dst_meta);
                    out.pending_meta_ups.push(MetaUploadItem {
                        drive_id: node.drive_id.clone(),
                        parent_id: node.parent_id.clone(),
                        existing_file_id: Some(node.id.clone()),
                        file_name: node.name.clone(),
                        rel_path,
                        src: dst_meta,
                        preloaded_bytes,
                    });
                }
            }
            _ => {}
        }
    }

    /// Shared helper for uploading pending metadata batches (used by both FullTree overwrite
    /// uploads and local-only new metadata uploads) and committing uploaded nodes under `drive_locks`.
    async fn upload_pending_metadata_batch(
        &self,
        task: &SyncTask,
        cfg: MetaUploadBatchCfg<'_>,
        items: Vec<MetaUploadItem>,
        stats: &mut SyncExecutionStats,
        was_cancelled: Option<&mut bool>,
    ) -> Result<()> {
        let (w_accts, w_pkey, w_strat, w_cd) = self
            .resolve_drive_write_pool(cfg.drive, cfg.acc, None, false)
            .await;
        if w_accts.is_empty() {
            stats.errors.push(cfg.empty_pool_error.to_string());
            return Ok(());
        }
        let up_conc = Self::resolve_meta_upload_streams(
            cfg.meta_upload_streams,
            w_accts.len(),
            cfg.meta_upload_cap,
            items.len(),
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
                items,
                &write_pool,
                MetaUploadOptions {
                    concurrency: up_conc,
                    use_resumable: false,
                    upsert_node_immediately: false,
                    control: Some(cfg.task_ctrl.clone()),
                },
            )
            .await;
        if let Some(cancel_flag) = was_cancelled {
            if up_outcome.was_cancelled {
                *cancel_flag = true;
            }
        }
        let mut uploaded_nodes = Vec::with_capacity(up_outcome.uploaded_items.len());
        for (rel_s, up_node) in up_outcome.uploaded_items {
            stats.meta_uploaded += 1;
            if cfg.record_sample_actions && stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                stats.sample_actions.push(format!("[上传元数据] {}", rel_s));
            }
            uploaded_nodes.push(up_node);
        }
        for (_rel, err) in up_outcome.errors {
            stats.errors.push(err);
        }
        if !uploaded_nodes.is_empty() {
            let _commit_guard = if !task.drive_id.is_empty() && !cfg.drive_lock_held {
                let lock = self.lock_for_drive(&task.drive_id);
                Some(lock_mutex_owned_cancellable(lock, Some(cfg.task_ctrl)).await?)
            } else {
                None
            };
            let _ = self
                .db
                .run_blocking_write(move |db| {
                    db.record_self_uploads_and_upsert_nodes(&uploaded_nodes)
                })
                .await;
        }
        Ok(())
    }

    async fn scan_orphan_files(
        &self,
        task: &SyncTask,
        rules: &FullSyncRules,
        task_ctrl: &Arc<JobControl>,
        state: &mut FullSyncRunState,
    ) -> Result<OrphanScanResult> {
        let expected_strm_count = state.expected_strm_paths.len();
        // CRITICAL: Never run orphan cleanup if cancelled midway, otherwise un-scanned
        // existing STRMs would be falsely treated as orphans and deleted.
        if state.was_cancelled {
            self.record_cancelled_orphan_skip(task, &mut state.stats);
            return Ok(OrphanScanResult {
                expected_strm_count,
                stale_strms: Vec::new(),
                local_only_metas: Vec::new(),
            });
        }

        let roots_bg = state.scanned_roots.clone();
        let exp_strms_bg = std::mem::take(&mut state.expected_strm_paths);
        let exp_metas_bg = std::mem::take(&mut state.expected_meta_paths);
        let meta_exts_bg = rules.meta_exts.clone();
        let ctrl_bg = task_ctrl.clone();
        let (scan_result, orphan_cancelled) = tokio::task::spawn_blocking(move || {
            Self::scan_orphan_files_blocking(
                &roots_bg,
                &exp_strms_bg,
                &exp_metas_bg,
                &meta_exts_bg,
                &ctrl_bg,
            )
        })
        .await
        .map_err(|e| anyhow!("孤儿扫描任务异常: {}", e))?;

        if orphan_cancelled {
            state.was_cancelled = true;
            self.record_cancelled_orphan_skip(task, &mut state.stats);
            return Ok(OrphanScanResult {
                expected_strm_count,
                stale_strms: Vec::new(),
                local_only_metas: Vec::new(),
            });
        }
        Ok(scan_result)
    }

    fn normalized_path_depth(norm_key: &str) -> usize {
        norm_key.split('/').filter(|seg| !seg.is_empty()).count()
    }

    pub(super) fn scan_orphan_files_blocking(
        roots: &[(PathBuf, String)],
        expected_strms: &PathLookupSet,
        expected_metas: &PathLookupSet,
        meta_exts: &HashSet<String>,
        ctrl: &JobControl,
    ) -> (OrphanScanResult, bool) {
        // Walk deepest mapping roots first and track visited normalized paths so overlapping
        // parent/child roots record each file once and attribute nested metadata to the deepest root.
        let mut ordered_roots: Vec<(&PathBuf, &String, usize, usize)> = roots
            .iter()
            .map(|(root, cloud_path)| {
                let norm_key = Self::normalize_strm_dir_key(root);
                let depth = Self::normalized_path_depth(&norm_key);
                (root, cloud_path, depth, norm_key.len())
            })
            .collect();
        ordered_roots.sort_by(|a, b| b.2.cmp(&a.2).then_with(|| b.3.cmp(&a.3)));

        let mut visited_files: HashSet<String> = HashSet::new();
        let mut stale_strms: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut local_only_metas: Vec<LocalOnlyMetaItem> = Vec::new();
        let mut cancelled = false;
        for (m_strm_root, m_cloud_path, _, _) in ordered_roots {
            if ctrl.is_cancelled() {
                cancelled = true;
                break;
            }
            if !m_strm_root.exists() {
                continue;
            }
            for entry in WalkDir::new(m_strm_root)
                .into_iter()
                .filter_entry(|e| {
                    !(e.file_type().is_dir()
                        && e.file_name()
                            .to_string_lossy()
                            .starts_with(META_STAGE_DIR_PREFIX))
                })
                .flatten()
            {
                if ctrl.is_cancelled() {
                    cancelled = true;
                    break;
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                let p = entry.path().to_path_buf();
                let visited_key = Self::normalize_strm_dir_key(&p);
                if !visited_files.insert(visited_key) {
                    continue;
                }
                let fname = entry.file_name().to_string_lossy();
                let ext = file_ext_lower(&fname);
                if ext == ".strm" {
                    if !expected_strms.contains(&p) {
                        stale_strms.push((p, m_strm_root.clone()));
                    }
                } else if meta_exts.contains(&ext) && !expected_metas.contains(&p) {
                    if let Ok(rel_os) = p.strip_prefix(m_strm_root) {
                        let rel_s = rel_os.to_string_lossy().replace('\\', "/");
                        local_only_metas.push(LocalOnlyMetaItem {
                            local_path: p,
                            rel_path: rel_s,
                            ext,
                            cloud_path: m_cloud_path.clone(),
                        });
                    }
                }
            }
            if cancelled {
                break;
            }
        }
        (
            OrphanScanResult {
                expected_strm_count: expected_strms.len(),
                stale_strms,
                local_only_metas,
            },
            cancelled,
        )
    }

    fn record_cancelled_orphan_skip(&self, task: &SyncTask, stats: &mut SyncExecutionStats) {
        stats
            .sample_actions
            .push("[已手动停止] 已跳过孤儿清理阶段，本次已生成的 STRM 已保留".into());
        self.emit_log(
            "WARN",
            "TaskSync",
            format!(
                "任务 '{}' 已手动停止，安全跳过孤儿清理（本次已新建 {} STRM）",
                task.name, stats.strm_created
            ),
        );
    }

    async fn execute_or_guard_orphan_strms(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        expected_strm_count: usize,
        stale_strms: Vec<(PathBuf, PathBuf)>,
        state: &mut FullSyncRunState,
    ) -> Result<Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>> {
        let dry_run = ctx.dry_run;
        let current_net_deletes = stale_strms.len().saturating_sub(state.stats.strm_created);
        let cb_reason = if dry_run || state.was_cancelled || current_net_deletes == 0 {
            None
        } else {
            let recent_net_deletes = self.recent_task_delete_count(&task.id).await?;
            let total_existing =
                (expected_strm_count + stale_strms.len()).saturating_add(recent_net_deletes);
            Self::evaluate_circuit_breaker_with_window(
                task.circuit_breaker_enabled,
                task.max_delete_count,
                task.max_delete_ratio,
                current_net_deletes,
                recent_net_deletes,
                super::INCREMENTAL_DELETE_WINDOW_MINS,
                total_existing,
            )
        };

        if let Some(trigger) = cb_reason {
            let batch = PendingApprovalBatch {
                id: Uuid::new_v4().to_string(),
                kind: ApprovalBatchKind::DeleteCircuitBreaker,
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                created_at: Utc::now(),
                reason: trigger.message,
                breaker_meta: Some(trigger.meta),
                delete_strm_paths: stale_strms
                    .iter()
                    .map(|(p, _)| p.to_string_lossy().to_string())
                    .collect(),
                delete_folder_paths: Vec::new(),
                delete_meta_paths: Vec::new(),
                oversized_meta_items: Vec::new(),
            };
            state.stats.circuit_breaker_triggered = true;
            state.stats.pending_approval_id = Some(batch.id.clone());
            return Ok(Some((batch, trigger.reason)));
        }

        if stale_strms.is_empty() {
            return Ok(None);
        }

        let enable_gc = task.enable_paired_orphan_gc;
        let protect_subs = task.protect_subtitles_on_delete;
        let clean_empty = task.clean_empty_folders;
        let sample_room =
            super::MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len());
        let (deleted_cnt, gc_cnt, sample_actions, del_events) =
            tokio::task::spawn_blocking(move || {
                let mut del_cnt = 0usize;
                let mut gc_total = 0usize;
                let mut samples: Vec<String> = Vec::new();
                let mut events: Vec<DownstreamChangeEvent> = Vec::with_capacity(stale_strms.len());
                let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
                for (sp, m_strm_root) in &stale_strms {
                    if !dry_run {
                        let _ = std::fs::remove_file(sp);
                    }
                    del_cnt += 1;
                    if samples.len() < sample_room {
                        samples.push(format!("[-失效STRM] {}", sp.display()));
                    }
                    events.push(DownstreamChangeEvent {
                        action: "delete".into(),
                        media_kind: "strm".into(),
                        is_dir: false,
                        cloud_rel_path: String::new(),
                        local_path: sp.to_string_lossy().to_string(),
                        file_size: 0,
                    });
                    if enable_gc {
                        gc_batches_by_root
                            .entry(m_strm_root.clone())
                            .or_default()
                            .push(sp.clone());
                    }
                }
                for (m_strm_root, batch_paths) in gc_batches_by_root {
                    if let Ok(gc_list) = gc_after_strms_deleted_batch(
                        &m_strm_root,
                        &batch_paths,
                        protect_subs,
                        clean_empty,
                        dry_run,
                    ) {
                        gc_total += gc_list.len();
                    }
                }
                (del_cnt, gc_total, samples, events)
            })
            .await
            .map_err(|e| anyhow!("清理失效 STRM 任务异常: {}", e))?;

        state.stats.strm_deleted += deleted_cnt;
        state.stats.meta_deleted_or_gc += gc_cnt;
        state.stats.sample_actions.extend(sample_actions);
        state.downstream_events.extend(del_events);
        if !dry_run {
            let actual_net_deletes = deleted_cnt.saturating_sub(state.stats.strm_created);
            self.record_task_deletes(&task.id, actual_net_deletes)
                .await?;
        }
        Ok(None)
    }

    async fn persist_full_sync_pending_approval(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        batch: PendingApprovalBatch,
        trigger_reason: crate::engine::CircuitBreakerReason,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        if !task.drive_id.is_empty() && !ctx.drive_lock_held {
            let lock = self.lock_for_drive(&task.drive_id);
            let _guard = lock_mutex_cancellable(&lock, Some(ctx.task_ctrl)).await?;
            self.db.save_pending_approval(&batch).await?;
        } else {
            self.db.save_pending_approval(&batch).await?;
        }
        crate::metrics::record_circuit_breaker_trigger("full_sync", trigger_reason.as_str());
        state.stats.pending_approval_id = Some(batch.id);
        self.emit_log("WARN", "DeleteGuard", &batch.reason);
        state.extra_broadcasts.push(PendingBroadcast {
            event_kind: "circuit_breaker".into(),
            title: "StrmFlow 全量同步删除阈值告警".into(),
            body: batch.reason.clone(),
        });
        Ok(())
    }

    pub(super) fn populate_folder_id_cache(
        folder_id_cache: &mut HashMap<String, Option<String>>,
        mapping_cloud_path: &str,
        preloaded: &PreloadedSubtree,
    ) {
        folder_id_cache
            .entry(mapping_cloud_path.to_string())
            .or_insert_with(|| Some(preloaded.root_folder_id.clone()));
        let trimmed_root = mapping_cloud_path.trim_end_matches('/');
        for (node, rel_path) in &preloaded.items {
            if node.is_dir {
                let full_dir_cp = format!("{}/{}", trimmed_root, rel_path);
                // Keep the first ID for duplicate sibling directories to match SQLite LIMIT 1.
                folder_id_cache
                    .entry(full_dir_cp)
                    .or_insert_with(|| Some(node.id.clone()));
            }
        }
    }

    async fn reconcile_local_only_metadata(
        &self,
        task: &SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        snapshot: &FullSyncSnapshot,
        local_only_metas: Vec<LocalOnlyMetaItem>,
        pending_approval: &mut Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        let mut pending_local_uploads: Vec<MetaUploadItem> = Vec::new();
        let mut local_metas_to_delete: Vec<(PathBuf, String)> = Vec::new();
        let mut upload_candidates: Vec<(LocalOnlyMetaItem, String)> = Vec::new();

        let existing_local_only_metas = if local_only_metas.is_empty() {
            Vec::new()
        } else {
            tokio::task::spawn_blocking(move || {
                local_only_metas
                    .into_iter()
                    .filter(|item| item.local_path.exists())
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(|e| anyhow!("检查本地多余元数据状态任务异常: {}", e))?
        };

        let has_drive_and_acc = snapshot.maybe_drive.is_some() && snapshot.maybe_acc.is_some();
        for item in existing_local_only_metas {
            let can_upload =
                ctx.rules.upload_exts.contains(&item.ext) && !is_stream_tech_cache(&item.rel_path);
            let dec = evaluate_alive_metadata(
                task,
                AliveMetaInput {
                    cloud_exists: false,
                    local_exists: true,
                    same_content: false,
                    cloud_mtime: 0,
                    local_mtime: 0,
                    cloud_explicitly_deleted_event: false,
                    allowed_for_upload: can_upload,
                },
            );
            match dec {
                AliveMetaDecision::DeleteLocal => {
                    local_metas_to_delete.push((item.local_path, item.rel_path));
                }
                AliveMetaDecision::UploadNewToCloud => {
                    if !has_drive_and_acc {
                        continue;
                    }
                    let parent_rel = Path::new(&item.rel_path)
                        .parent()
                        .map(|p| p.to_string_lossy().replace('\\', "/"))
                        .unwrap_or_default();
                    let full_parent_cp = if parent_rel.is_empty() {
                        item.cloud_path.clone()
                    } else {
                        format!("{}/{}", item.cloud_path.trim_end_matches('/'), parent_rel)
                    };
                    upload_candidates.push((item, full_parent_cp));
                }
                _ => {}
            }
        }

        if let (Some(ref drive), Some(_)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) {
            if !upload_candidates.is_empty() {
                let mut missing_seen: HashSet<&str> = HashSet::new();
                let mut missing_paths: Vec<String> = Vec::new();
                for (_, full_parent_cp) in &upload_candidates {
                    if !state.folder_id_cache.contains_key(full_parent_cp)
                        && missing_seen.insert(full_parent_cp.as_str())
                    {
                        missing_paths.push(full_parent_cp.clone());
                    }
                }
                if !missing_paths.is_empty() {
                    let drive_id = drive.drive_id.clone();
                    if let Ok(resolved) = self
                        .db
                        .run_blocking(move |db| {
                            db.find_folder_ids_by_paths(&drive_id, &missing_paths)
                        })
                        .await
                    {
                        state.folder_id_cache.extend(resolved);
                    }
                }

                for (item, full_parent_cp) in upload_candidates {
                    let Some(Some(parent_fid)) = state.folder_id_cache.get(&full_parent_cp) else {
                        continue;
                    };
                    if ctx.dry_run {
                        state.stats.meta_uploaded += 1;
                        if state.stats.sample_actions.len() < super::MAX_SAMPLE_ACTIONS {
                            state
                                .stats
                                .sample_actions
                                .push(format!("[拟上传] {}", item.rel_path));
                        }
                    } else {
                        let fname = item
                            .local_path
                            .file_name()
                            .map(|n| n.to_string_lossy().to_string())
                            .unwrap_or_default();
                        pending_local_uploads.push(MetaUploadItem {
                            drive_id: drive.drive_id.clone(),
                            parent_id: parent_fid.clone(),
                            existing_file_id: None,
                            file_name: fname,
                            rel_path: item.rel_path,
                            src: item.local_path,
                            preloaded_bytes: None,
                        });
                    }
                }
            }
        }

        if !local_metas_to_delete.is_empty() {
            if state.stats.circuit_breaker_triggered {
                if let Some((ref mut batch, _)) = pending_approval {
                    batch.delete_meta_paths.extend(
                        local_metas_to_delete
                            .into_iter()
                            .map(|(lp, _)| lp.to_string_lossy().to_string()),
                    );
                }
            } else {
                let sample_room =
                    super::MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len());
                let dry_run = ctx.dry_run;
                let (deleted_cnt, samples) = tokio::task::spawn_blocking(move || {
                    let mut cnt = 0usize;
                    let mut samples = Vec::new();
                    for (lp, rel_s) in local_metas_to_delete {
                        if !dry_run {
                            let _ = std::fs::remove_file(&lp);
                        }
                        cnt += 1;
                        if samples.len() < sample_room {
                            samples.push(format!("[-多余元数据] {}", rel_s));
                        }
                    }
                    (cnt, samples)
                })
                .await
                .map_err(|e| anyhow!("清理多余元数据任务异常: {}", e))?;
                state.stats.meta_deleted_or_gc += deleted_cnt;
                state.stats.sample_actions.extend(samples);
            }
        }

        if !state.was_cancelled && !pending_local_uploads.is_empty() {
            // Snapshot local upload bytes while `strm_dir_locks` is still held so unlocked HTTP
            // uploads do not race with concurrent local mutations. Enforce per-file and batch
            // byte caps so large metadata files fall back to on-demand reads without OOM risk.
            let ctrl = Arc::clone(ctx.task_ctrl);
            let mut preload_budget = UploadPreloadBudget::default_caps();
            let (preloaded_uploads, cancelled) = tokio::task::spawn_blocking(move || {
                let mut cancelled = false;
                for item in &mut pending_local_uploads {
                    if ctrl.is_cancelled() {
                        cancelled = true;
                        break;
                    }
                    item.preloaded_bytes = preload_budget.try_preload_file(&item.src);
                }
                (pending_local_uploads, cancelled)
            })
            .await
            .map_err(|e| anyhow!("预读本地元数据任务异常: {}", e))?;
            if cancelled {
                state.was_cancelled = true;
            } else {
                state.pending_local_meta_ups.extend(preloaded_uploads);
            }
        }
        Ok(())
    }

    async fn finalize_full_sync_run(
        &self,
        task: &mut SyncTask,
        cfg: AppConfig,
        ctx: &FullSyncRunCtx<'_>,
        mut state: FullSyncRunState,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        if !ctx.dry_run && !state.was_cancelled && !state.pending_oversized_meta.is_empty() {
            let pending_items = std::mem::take(&mut state.pending_oversized_meta);
            if let Some(batch_id) = self
                .enqueue_oversized_meta_approval_if_needed(
                    task,
                    pending_items,
                    ctx.dry_run,
                    ctx.drive_lock_held,
                    Some(ctx.task_ctrl),
                )
                .await?
            {
                if state.stats.pending_approval_id.is_none() {
                    state.stats.pending_approval_id = Some(batch_id);
                }
            }
        }
        let stats = state.stats;
        if !ctx.dry_run && stats.meta_oversize_skipped > 0 && !task.oversized_meta_approval_enabled
        {
            crate::metrics::record_oversized_meta_action("silent_ignored");
            tracing::info!(
                task_id = %task.id,
                skipped = stats.meta_oversize_skipped,
                limit_mb = task.max_meta_size_mb,
                "Silently ignored oversized metadata files because approval reminders are disabled"
            );
            self.emit_log(
                "INFO",
                "OversizedMetaGuard",
                format!(
                    "任务 '{}' 跳过了 {} 个超过 {} MB 上限的元数据文件（已关闭待办提醒，自动静默忽略）",
                    task.name, stats.meta_oversize_skipped, task.max_meta_size_mb
                ),
            );
        }
        if !ctx.dry_run && stats.duplicate_conflicts_skipped > 0 {
            self.emit_log(
                "WARN",
                "DuplicateGuard",
                format!(
                    "任务 '{}' 树同步检测到 {} 个 STRM 位于云端重名目录/重名文件下，已自动跳过生成（请前往「网盘与目录树 → 重名检测与整合」合并后再同步，或按需强制生成）",
                    task.name, stats.duplicate_conflicts_skipped
                ),
            );
        }

        if ctx.dry_run {
            return Ok((stats, None));
        }

        let has_effective_activity = stats.strm_created > 0
            || stats.strm_updated > 0
            || stats.strm_deleted > 0
            || stats.folders_fast_deleted > 0
            || stats.meta_downloaded > 0
            || stats.meta_uploaded > 0
            || stats.meta_deleted_or_gc > 0
            || stats.meta_oversize_skipped > 0
            || stats.duplicate_conflicts_skipped > 0
            || stats.circuit_breaker_triggered
            || !stats.errors.is_empty();

        if !ctx.skip_empty_history || has_effective_activity {
            self.persist_full_sync_status_and_events(task, ctx, state.was_cancelled, &stats)
                .await?;
        }

        let pending_downstream = self
            .build_full_sync_downstream(
                task,
                cfg,
                &stats,
                state.scanned_roots,
                state.downstream_events,
                state.extra_broadcasts,
            )
            .await;
        Ok((stats, pending_downstream))
    }

    async fn persist_full_sync_status_and_events(
        &self,
        task: &mut SyncTask,
        ctx: &FullSyncRunCtx<'_>,
        was_cancelled: bool,
        stats: &SyncExecutionStats,
    ) -> Result<()> {
        task.last_run_at = Some(Utc::now());
        task.last_status = if was_cancelled {
            format!(
                "{} (已手动停止): +{} / -0 STRM ({}ms)",
                ctx.mode_label, stats.strm_created, stats.duration_ms
            )
        } else if stats.duplicate_conflicts_skipped > 0 {
            format!(
                "{}: +{} / -{} STRM, 跳过重名冲突 {} ({}ms)",
                ctx.mode_label,
                stats.strm_created,
                stats.strm_deleted,
                stats.duplicate_conflicts_skipped,
                stats.duration_ms
            )
        } else {
            format!(
                "{}: +{} / -{} STRM ({}ms)",
                ctx.mode_label, stats.strm_created, stats.strm_deleted, stats.duration_ms
            )
        };
        {
            let _commit_guard = if !task.drive_id.is_empty() && !ctx.drive_lock_held {
                let lock = self.lock_for_drive(&task.drive_id);
                if was_cancelled {
                    tokio::time::timeout(Duration::from_millis(250), lock.lock_owned())
                        .await
                        .ok()
                } else {
                    Some(lock_mutex_owned_cancellable(lock, Some(ctx.task_ctrl)).await?)
                }
            } else {
                None
            };
            let task_id = task.id.clone();
            let last_run_at = task.last_run_at;
            let last_status = task.last_status.clone();
            let stats_to_save = stats.clone();
            let _ = self
                .db
                .run_blocking_write(move |db| {
                    let _ = db.update_task_run_status(&task_id, last_run_at, &last_status);
                    let _ = db.append_history(&stats_to_save);
                    Ok(())
                })
                .await;
        }

        self.emit_log(
            "SUCCESS",
            "TaskSync",
            format!(
                "任务 '{}' 「{}」完成：+{} / -{} STRM，元数据 +{}/-{}，耗时 {}ms",
                task.name,
                ctx.friendly_action,
                stats.strm_created,
                stats.strm_deleted,
                stats.meta_downloaded,
                stats.meta_deleted_or_gc,
                stats.duration_ms
            ),
        );
        let drive_opt = if task.drive_id.is_empty() {
            None
        } else {
            Some(task.drive_id.clone())
        };
        self.emit_internal_event(
            "task_completed",
            drive_opt.clone(),
            Some(task.id.clone()),
            serde_json::json!({
                "task_id": task.id,
                "task_name": task.name,
                "mode": ctx.mode_label,
                "strm_created": stats.strm_created,
                "strm_deleted": stats.strm_deleted,
            }),
        );
        if stats.circuit_breaker_triggered {
            self.emit_internal_event(
                "circuit_breaker_triggered",
                drive_opt,
                Some(task.id.clone()),
                serde_json::json!({
                    "task_id": task.id,
                    "task_name": task.name,
                }),
            );
        }
        Ok(())
    }

    async fn build_full_sync_downstream(
        &self,
        task: &SyncTask,
        cfg: AppConfig,
        stats: &SyncExecutionStats,
        scanned_roots: Vec<(PathBuf, String)>,
        downstream_events: Vec<DownstreamChangeEvent>,
        extra_broadcasts: Vec<PendingBroadcast>,
    ) -> Option<PendingTaskDownstream> {
        if downstream_events.is_empty() && extra_broadcasts.is_empty() {
            return None;
        }
        let protected_roots: Vec<String> = scanned_roots
            .iter()
            .flat_map(|(r, cp)| [norm_slash_path(&r.to_string_lossy()), norm_slash_path(cp)])
            .collect();
        if !downstream_events.is_empty() {
            self.record_downstream_media_activities(
                task,
                &downstream_events,
                stats.meta_deleted_or_gc,
            )
            .await;
        }
        Some(PendingTaskDownstream {
            cfg,
            task_name: task.name.clone(),
            drive_id: task.drive_id.clone(),
            protected_roots,
            downstream_events,
            broadcast_event: "sync_task".into(),
            broadcast_title: "StrmFlow 同步任务完成".into(),
            stats: stats.clone(),
            extra_broadcasts,
        })
    }
}

pub(super) fn build_full_local_oversized_meta_item_key(
    mapping_root: &str,
    rel_path: &str,
) -> String {
    let mut norm_root = mapping_root.trim().replace('\\', "/");
    if let Some(stripped) = norm_root.strip_prefix("//?/") {
        norm_root = stripped.to_string();
    }
    let norm_root = norm_root.trim_end_matches('/');
    let norm_rel = rel_path.trim().replace('\\', "/");
    let norm_rel = norm_rel.trim_start_matches('/');
    if norm_root.is_empty() {
        norm_rel.to_string()
    } else {
        format!("{}/{}", norm_root, norm_rel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gdrive::GoogleDriveHub;
    use crate::integrations::IntegrationDispatcher;

    fn make_orphan_test_task(strm_root: &Path) -> SyncTask {
        SyncTask {
            id: format!("orphan_task_{}", Uuid::new_v4().simple()),
            name: "OrphanScanTask".into(),
            enabled: true,
            drive_id: String::new(),
            cloud_monitor_path: "/MediaDrive".into(),
            cloud_monitor_folder_id: String::new(),
            local_mount_root: String::new(),
            strm_output_dir: strm_root.to_string_lossy().to_string(),
            folder_mappings: vec![],
            mount_check_group_id: String::new(),
            realtime_webhook_enabled: true,
            poll_interval_seconds: 300,
            full_sync_interval_hours: 0,
            num_threads: 0,
            meta_download_cap: 0,
            meta_upload_streams: 0,
            meta_upload_cap: 0,
            strm_mode: StrmMode::Local,
            cloud_link_type: CloudLinkType::Alist,
            cloud_base_url: String::new(),
            cloud_url_suffix: String::new(),
            strm_strip_prefix: String::new(),
            strm_exts: ".mkv".into(),
            min_video_size_mb: 0,
            exclude_keywords: String::new(),
            skip_bdmv_fragments: true,
            force_overwrite_strm: false,
            download_missing_meta: true,
            meta_download_source: MetaDownloadSource::DriveApi,
            meta_exts: ".nfo,.jpg".into(),
            max_meta_size_mb: 100,
            oversized_meta_approval_enabled: true,
            conflict_policy: MetaConflictPolicy::CloudOverwrite,
            local_only_policy: MetaLocalOnlyPolicy::KeepLocal,
            upload_meta_whitelist: ".nfo".into(),
            enable_paired_orphan_gc: false,
            protect_subtitles_on_delete: true,
            clean_empty_folders: false,
            direct_folder_delete_fastpath: true,
            circuit_breaker_enabled: true,
            max_delete_count: 100,
            max_delete_ratio: 0.40,
            last_run_at: None,
            last_status: String::new(),
        }
    }

    fn make_run_state(
        strm_root: &Path,
        expected_strm_paths: PathLookupSet,
        expected_meta_paths: PathLookupSet,
    ) -> FullSyncRunState {
        FullSyncRunState {
            stats: SyncExecutionStats::default(),
            was_cancelled: false,
            scanned_entries_total: 0,
            last_progress_report: Instant::now(),
            expected_strm_paths,
            expected_meta_paths,
            downstream_events: Vec::new(),
            extra_broadcasts: Vec::new(),
            scanned_roots: vec![(strm_root.to_path_buf(), "/MediaDrive".into())],
            folder_id_cache: HashMap::new(),
            cached_read_pool: None,
            pending_meta_dls: Vec::new(),
            pending_oversized_meta: Vec::new(),
            pending_overwrite_meta_ups: Vec::new(),
            pending_local_meta_ups: Vec::new(),
            upload_preload_budget: UploadPreloadBudget::default_caps(),
        }
    }

    #[tokio::test]
    async fn test_scan_orphan_files_moves_expected_sets_and_preserves_circuit_breaker_parity() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(&tmp.path().join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher);
        let ctrl = Arc::new(JobControl::new());

        // Case A: 95 expected STRMs + 55 stale STRMs -> total_existing = 150, ratio = 55/150 = 36.7% < 40%.
        // If expected_strm_count were lost after std::mem::take, total_existing would drop to 55 and falsely trigger.
        let root_a = tmp.path().join("case_a");
        std::fs::create_dir_all(&root_a).unwrap();
        let mut expected_strms_a = PathLookupSet::new();
        for i in 0..95 {
            let p = root_a.join(format!("keep_{:03}.strm", i));
            std::fs::write(&p, b"/mnt/keep.mkv").unwrap();
            expected_strms_a.insert(p);
        }
        for i in 0..55 {
            let p = root_a.join(format!("stale_{:03}.strm", i));
            std::fs::write(&p, b"/mnt/stale.mkv").unwrap();
        }
        let expected_meta_a = root_a.join("keep_000.nfo");
        let local_only_meta_a = root_a.join("extra_local.nfo");
        std::fs::write(&expected_meta_a, b"<movie/>").unwrap();
        std::fs::write(&local_only_meta_a, b"<movie/>").unwrap();
        let mut expected_metas_a = PathLookupSet::new();
        expected_metas_a.insert(expected_meta_a);

        let task_a = make_orphan_test_task(&root_a);
        let rules_a = FullSyncRules::from_task(&task_a);
        let mut state_a = make_run_state(&root_a, expected_strms_a, expected_metas_a);
        let orphans_a = coord
            .scan_orphan_files(&task_a, &rules_a, &ctrl, &mut state_a)
            .await
            .unwrap();

        assert!(
            state_a.expected_strm_paths.is_empty(),
            "expected_strm_paths should be moved out via std::mem::take"
        );
        assert!(
            state_a.expected_meta_paths.is_empty(),
            "expected_meta_paths should be moved out via std::mem::take"
        );
        assert_eq!(orphans_a.expected_strm_count, 95);
        assert_eq!(orphans_a.stale_strms.len(), 55);
        assert_eq!(orphans_a.local_only_metas.len(), 1);
        assert_eq!(orphans_a.local_only_metas[0].local_path, local_only_meta_a);

        let ctx_a = FullSyncRunCtx {
            mode: SyncTriggerMode::FullTree,
            mode_label: "全量树同步",
            friendly_action: "全量同步",
            dry_run: false,
            duplicate_policy: DuplicateStrmPolicy::Skip,
            skip_empty_history: false,
            drive_lock_held: true,
            rules: &rules_a,
            task_job_id: "job-a",
            task_ctrl: &ctrl,
        };
        coord
            .execute_or_guard_orphan_strms(
                &task_a,
                &ctx_a,
                orphans_a.expected_strm_count,
                orphans_a.stale_strms,
                &mut state_a,
            )
            .await
            .unwrap();
        assert!(!state_a.stats.circuit_breaker_triggered);
        assert_eq!(state_a.stats.strm_deleted, 55);

        // Case B: 45 expected STRMs + 55 stale STRMs -> total_existing = 100, ratio = 55/100 = 55% >= 40%.
        // Circuit breaker must trigger and leave all stale STRMs untouched.
        let root_b = tmp.path().join("case_b");
        std::fs::create_dir_all(&root_b).unwrap();
        let mut expected_strms_b = PathLookupSet::new();
        for i in 0..45 {
            let p = root_b.join(format!("keep_{:03}.strm", i));
            std::fs::write(&p, b"/mnt/keep.mkv").unwrap();
            expected_strms_b.insert(p);
        }
        let mut stale_paths_b = Vec::new();
        for i in 0..55 {
            let p = root_b.join(format!("stale_{:03}.strm", i));
            std::fs::write(&p, b"/mnt/stale.mkv").unwrap();
            stale_paths_b.push(p);
        }

        let task_b = make_orphan_test_task(&root_b);
        let rules_b = FullSyncRules::from_task(&task_b);
        let mut state_b = make_run_state(&root_b, expected_strms_b, PathLookupSet::new());
        let orphans_b = coord
            .scan_orphan_files(&task_b, &rules_b, &ctrl, &mut state_b)
            .await
            .unwrap();

        assert!(state_b.expected_strm_paths.is_empty());
        assert_eq!(orphans_b.expected_strm_count, 45);
        assert_eq!(orphans_b.stale_strms.len(), 55);

        let ctx_b = FullSyncRunCtx {
            mode: SyncTriggerMode::FullTree,
            mode_label: "全量树同步",
            friendly_action: "全量同步",
            dry_run: false,
            duplicate_policy: DuplicateStrmPolicy::Skip,
            skip_empty_history: false,
            drive_lock_held: true,
            rules: &rules_b,
            task_job_id: "job-b",
            task_ctrl: &ctrl,
        };
        coord
            .execute_or_guard_orphan_strms(
                &task_b,
                &ctx_b,
                orphans_b.expected_strm_count,
                orphans_b.stale_strms,
                &mut state_b,
            )
            .await
            .unwrap();
        assert!(state_b.stats.circuit_breaker_triggered);
        assert!(state_b.stats.pending_approval_id.is_some());
        assert_eq!(state_b.stats.strm_deleted, 0);
        assert!(stale_paths_b.iter().all(|p| p.exists()));
    }

    #[tokio::test]
    async fn test_oversized_meta_guard_selective_approval_ignore_and_mute() {
        let tmp = tempfile::tempdir().unwrap();
        let mount_root = tmp.path().join("mount");
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&mount_root).unwrap();
        std::fs::create_dir_all(&strm_root).unwrap();

        std::fs::write(mount_root.join("small.nfo"), b"small-meta").unwrap();
        std::fs::write(mount_root.join("big1.nfo"), vec![b'A'; 2 * 1024 * 1024]).unwrap();
        std::fs::write(mount_root.join("big2.nfo"), vec![b'B'; 3 * 1024 * 1024]).unwrap();

        let data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let db = Database::open(&data_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher)
            .with_allowed_local_roots(vec![mount_root.clone(), strm_root.clone()]);

        let mut task = make_orphan_test_task(&strm_root);
        task.id = "task-oversize-1".into();
        task.name = "OversizeTest".into();
        task.strm_mode = StrmMode::Local;
        task.meta_download_source = MetaDownloadSource::LocalMount;
        task.local_mount_root = mount_root.to_string_lossy().to_string();
        task.meta_exts = ".nfo".into();
        task.max_meta_size_mb = 1;
        task.oversized_meta_approval_enabled = true;
        db.upsert_task(&task).await.unwrap();

        let rep = coord
            .run_task_full_sync(&task.id, SyncTriggerMode::FullLocal, false, false)
            .await
            .unwrap();
        assert_eq!(rep.meta_downloaded, 1);
        assert_eq!(rep.meta_oversize_skipped, 2);
        assert_eq!(rep.oversized_meta_items.len(), 2);
        assert!(strm_root.join("small.nfo").exists());
        assert!(!strm_root.join("big1.nfo").exists());
        assert!(!strm_root.join("big2.nfo").exists());

        let approvals = db.list_pending_approvals().await.unwrap();
        assert_eq!(approvals.len(), 1);
        let batch = &approvals[0];
        assert_eq!(batch.kind, ApprovalBatchKind::OversizedMeta);
        assert_eq!(batch.oversized_meta_items.len(), 2);

        let big1_key = batch
            .oversized_meta_items
            .iter()
            .find(|i| i.rel_path == "big1.nfo")
            .expect("big1.nfo item should exist")
            .item_key
            .clone();
        let approved = coord
            .approve_pending_batch_with_selection(&batch.id, Some(vec![big1_key]))
            .await
            .unwrap();
        assert_eq!(approved.meta_downloaded, 1);
        assert_eq!(approved.meta_oversize_skipped, 1);
        assert!(strm_root.join("big1.nfo").exists());
        assert!(!strm_root.join("big2.nfo").exists());
        assert!(db.list_pending_approvals().await.unwrap().is_empty());

        // Re-run: big1.nfo is preserved (not orphan-deleted!), big2.nfo is still skipped
        // and does NOT re-create a pending approval batch.
        let rep2 = coord
            .run_task_full_sync(&task.id, SyncTriggerMode::FullLocal, false, false)
            .await
            .unwrap();
        assert_eq!(rep2.meta_oversize_skipped, 1);
        assert!(strm_root.join("big1.nfo").exists());
        assert!(db.list_pending_approvals().await.unwrap().is_empty());

        // Add a brand-new oversized file big3.nfo -> creates a fresh batch, then mute it
        std::fs::write(mount_root.join("big3.nfo"), vec![b'C'; 2 * 1024 * 1024]).unwrap();
        let rep3 = coord
            .run_task_full_sync(&task.id, SyncTriggerMode::FullLocal, false, false)
            .await
            .unwrap();
        assert_eq!(rep3.meta_oversize_skipped, 2);
        let approvals3 = db.list_pending_approvals().await.unwrap();
        assert_eq!(approvals3.len(), 1);
        assert_eq!(approvals3[0].oversized_meta_items.len(), 1);
        assert_eq!(
            approvals3[0].oversized_meta_items[0].item_key,
            build_full_local_oversized_meta_item_key(&mount_root.to_string_lossy(), "big3.nfo")
        );

        coord
            .reject_pending_batch(&approvals3[0].id, true)
            .await
            .unwrap();
        assert!(db.list_pending_approvals().await.unwrap().is_empty());
        let updated_task = db.get_task(&task.id).await.unwrap().unwrap();
        assert!(!updated_task.oversized_meta_approval_enabled);
    }

    #[tokio::test]
    async fn test_reject_pending_batch_returns_conflict_while_claimed() {
        let tmp = tempfile::tempdir().unwrap();
        let data_dir = tmp.path().join("data");
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&data_dir).unwrap();
        std::fs::create_dir_all(&strm_root).unwrap();

        let db = Database::open(&data_dir.join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db.clone(), gdrive, dispatcher)
            .with_allowed_local_roots(vec![strm_root.clone()]);

        let mut task = make_orphan_test_task(&strm_root);
        task.id = "task-oversize-conflict".into();
        task.name = "Oversized Conflict Test".into();
        task.oversized_meta_approval_enabled = true;
        db.upsert_task(&task).await.unwrap();

        let oversized_batch = PendingApprovalBatch {
            id: "batch-oversized-conflict".into(),
            kind: ApprovalBatchKind::OversizedMeta,
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            created_at: Utc::now(),
            reason: "oversized meta awaiting approval".into(),
            breaker_meta: None,
            delete_strm_paths: Vec::new(),
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: vec![PendingOversizedMetaItem {
                item_key: "big.nfo".into(),
                drive_id: task.drive_id.clone(),
                file_id: "file-big-1".into(),
                rel_path: "big.nfo".into(),
                full_cloud_path: "/big.nfo".into(),
                dst_path: strm_root.join("big.nfo").to_string_lossy().to_string(),
                local_mount_root: String::new(),
                use_local_mount: false,
                file_size: 2 * 1024 * 1024,
                limit_mb: 1,
            }],
        };
        db.save_pending_approval(&oversized_batch).await.unwrap();

        let delete_batch = PendingApprovalBatch {
            id: "batch-delete-conflict".into(),
            kind: ApprovalBatchKind::DeleteCircuitBreaker,
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            created_at: Utc::now(),
            reason: "delete circuit breaker awaiting approval".into(),
            breaker_meta: None,
            delete_strm_paths: vec![strm_root.join("movie.strm").to_string_lossy().to_string()],
            delete_folder_paths: Vec::new(),
            delete_meta_paths: Vec::new(),
            oversized_meta_items: Vec::new(),
        };
        db.save_pending_approval(&delete_batch).await.unwrap();

        let oversized_guard = coord
            .try_claim_pending_approval(&oversized_batch.id)
            .expect("claim guard for oversized batch");
        let delete_guard = coord
            .try_claim_pending_approval(&delete_batch.id)
            .expect("claim guard for delete batch");

        let oversized_err = coord
            .reject_pending_batch(&oversized_batch.id, true)
            .await
            .expect_err("rejecting claimed oversized batch must fail");
        assert_eq!(
            oversized_err.downcast_ref::<crate::engine::ApprovalBatchInFlightError>(),
            Some(&crate::engine::ApprovalBatchInFlightError::new(
                &oversized_batch.id
            ))
        );

        let delete_err = coord
            .reject_pending_batch(&delete_batch.id, false)
            .await
            .expect_err("rejecting claimed delete batch must fail");
        assert_eq!(
            delete_err.downcast_ref::<crate::engine::ApprovalBatchInFlightError>(),
            Some(&crate::engine::ApprovalBatchInFlightError::new(
                &delete_batch.id
            ))
        );

        assert!(db
            .get_pending_approval(&oversized_batch.id)
            .await
            .unwrap()
            .is_some());
        assert!(db
            .get_pending_approval(&delete_batch.id)
            .await
            .unwrap()
            .is_some());
        assert!(db
            .list_ignored_oversized_meta(&task.id)
            .await
            .unwrap()
            .is_empty());
        assert!(
            db.get_task(&task.id)
                .await
                .unwrap()
                .unwrap()
                .oversized_meta_approval_enabled
        );

        drop(oversized_guard);
        drop(delete_guard);

        coord
            .reject_pending_batch(&oversized_batch.id, true)
            .await
            .unwrap();
        coord
            .reject_pending_batch(&delete_batch.id, false)
            .await
            .unwrap();
        assert!(db.list_pending_approvals().await.unwrap().is_empty());
        assert_eq!(
            db.list_ignored_oversized_meta(&task.id)
                .await
                .unwrap()
                .get("big.nfo"),
            Some(&(2 * 1024 * 1024))
        );
        assert!(
            !db.get_task(&task.id)
                .await
                .unwrap()
                .unwrap()
                .oversized_meta_approval_enabled
        );
    }

    #[test]
    fn test_build_full_local_oversized_meta_item_key_disambiguates_linux_and_windows_mappings() {
        let linux_a = build_full_local_oversized_meta_item_key("/mnt/drive/Movies/", "poster.jpg");
        let linux_b = build_full_local_oversized_meta_item_key("/mnt/drive/TV", "/poster.jpg");
        assert_eq!(linux_a, "/mnt/drive/Movies/poster.jpg");
        assert_eq!(linux_b, "/mnt/drive/TV/poster.jpg");
        assert_ne!(linux_a, linux_b);

        let win_a =
            build_full_local_oversized_meta_item_key(r"\\?\D:\Mount\Movies\", r"Show\poster.jpg");
        let win_b = build_full_local_oversized_meta_item_key(r"D:\Mount\TV", r"\Show\poster.jpg");
        assert_eq!(win_a, "D:/Mount/Movies/Show/poster.jpg");
        assert_eq!(win_b, "D:/Mount/TV/Show/poster.jpg");
        assert_ne!(win_a, win_b);
    }

    #[tokio::test]
    async fn test_full_local_multi_mapping_oversized_meta_produces_distinct_item_keys() {
        let tmp = tempfile::tempdir().unwrap();
        let mount_a = tmp.path().join("mount_movies");
        let mount_b = tmp.path().join("mount_tv");
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&mount_a).unwrap();
        std::fs::create_dir_all(&mount_b).unwrap();
        std::fs::create_dir_all(&strm_root).unwrap();

        let oversized_payload = vec![b'x'; 2 * 1024 * 1024];
        std::fs::write(mount_a.join("poster.jpg"), &oversized_payload).unwrap();
        std::fs::write(mount_b.join("poster.jpg"), &oversized_payload).unwrap();

        let data_dir = tmp.path().join("data");
        std::fs::create_dir_all(&data_dir).unwrap();
        let db = crate::db::Database::open(&data_dir.join("test.db")).unwrap();
        let mut task = make_orphan_test_task(&strm_root);
        task.download_missing_meta = true;
        task.meta_download_source = MetaDownloadSource::LocalMount;
        task.meta_exts = ".jpg".into();
        task.max_meta_size_mb = 1;
        task.oversized_meta_approval_enabled = true;
        task.folder_mappings = vec![
            TaskFolderMapping {
                cloud_path: "/Movies".into(),
                strm_sub_dir: "Movies".into(),
                local_mount_path: mount_a.to_string_lossy().to_string(),
                ..Default::default()
            },
            TaskFolderMapping {
                cloud_path: "/TV".into(),
                strm_sub_dir: "TV".into(),
                local_mount_path: mount_b.to_string_lossy().to_string(),
                ..Default::default()
            },
        ];
        db.upsert_task(&task).await.unwrap();

        let coord = SyncCoordinator::new(
            db.clone(),
            GoogleDriveHub::new("", 4.0).unwrap(),
            IntegrationDispatcher::new().unwrap(),
        )
        .with_allowed_local_roots(vec![
            mount_a.clone(),
            mount_b.clone(),
            strm_root.clone(),
        ]);
        let stats = coord
            .run_task_full_sync_core(
                &task.id,
                SyncTriggerMode::FullLocal,
                false,
                false,
                DuplicateStrmPolicy::default(),
                None,
                true,
                None,
            )
            .await
            .unwrap();
        assert_eq!(stats.meta_oversize_skipped, 2);

        let batches = db.list_pending_approvals().await.unwrap();
        assert_eq!(batches.len(), 1);
        let items = &batches[0].oversized_meta_items;
        assert_eq!(items.len(), 2);
        let keys: HashSet<&str> = items.iter().map(|i| i.item_key.as_str()).collect();
        assert_eq!(keys.len(), 2);
        assert!(keys.contains(
            build_full_local_oversized_meta_item_key(&mount_a.to_string_lossy(), "poster.jpg")
                .as_str()
        ));
        assert!(keys.contains(
            build_full_local_oversized_meta_item_key(&mount_b.to_string_lossy(), "poster.jpg")
                .as_str()
        ));
        coord.shutdown_log_writer().await;
    }

    #[test]
    fn test_scan_orphan_files_blocking_case_modes_verbatim_and_trailing_dots() {
        use crate::path_utils::PathLookupMode;

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("library");
        let show_dir = root.join("anime").join("season 1");
        std::fs::create_dir_all(&show_dir).unwrap();

        let live_strm = show_dir.join("ep01.strm");
        let live_meta = show_dir.join("ep01.nfo");
        let trailing_strm = show_dir.join("ep02.strm");
        let orphan_strm = show_dir.join("stale.strm");
        let orphan_meta = show_dir.join("stale.nfo");
        for (p, content) in [
            (&live_strm, b"/mnt/ep01.mkv".as_slice()),
            (&live_meta, b"<episodedetails/>".as_slice()),
            (&trailing_strm, b"/mnt/ep02.mkv".as_slice()),
            (&orphan_strm, b"/mnt/stale.mkv".as_slice()),
            (&orphan_meta, b"<episodedetails/>".as_slice()),
        ] {
            std::fs::write(p, content).unwrap();
        }

        let roots = vec![(root.clone(), "/Drive/Library".to_string())];
        let meta_exts: HashSet<String> = [".nfo".to_string()].into_iter().collect();
        let ctrl = JobControl::new();

        let verbatim_expected_strm = PathBuf::from(format!(
            r"\\?\{}",
            root.join("Anime")
                .join("Season 1")
                .join("EP01.strm")
                .display()
        ));
        let trailing_expected_strm = root.join("Anime. ").join("Season 1").join("EP02.strm ");
        let case_expected_meta = root.join("Anime").join("Season 1").join("EP01.NFO");

        // Windows mode matches case mismatches, verbatim prefixes, and trailing dots/spaces.
        let mut win_strms = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
        win_strms.insert(&verbatim_expected_strm);
        win_strms.insert(&trailing_expected_strm);
        let mut win_metas = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
        win_metas.insert(&case_expected_meta);
        let (win_res, win_cancelled) = SyncCoordinator::scan_orphan_files_blocking(
            &roots, &win_strms, &win_metas, &meta_exts, &ctrl,
        );
        assert!(!win_cancelled);
        assert_eq!(win_res.expected_strm_count, 2);
        assert_eq!(win_res.stale_strms.len(), 1);
        assert_eq!(win_res.stale_strms[0].0, orphan_strm);
        assert_eq!(win_res.local_only_metas.len(), 1);
        assert_eq!(win_res.local_only_metas[0].local_path, orphan_meta);

        // macOS mode matches case mismatches and verbatim prefixes, but keeps trailing dots/spaces distinct.
        let mut mac_strms = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
        mac_strms.insert(&verbatim_expected_strm);
        mac_strms.insert(&trailing_expected_strm);
        let mut mac_metas = PathLookupSet::with_mode(PathLookupMode::CaseInsensitive);
        mac_metas.insert(&case_expected_meta);
        let (mac_res, mac_cancelled) = SyncCoordinator::scan_orphan_files_blocking(
            &roots, &mac_strms, &mac_metas, &meta_exts, &ctrl,
        );
        assert!(!mac_cancelled);
        let mac_stale: HashSet<PathBuf> = mac_res.stale_strms.into_iter().map(|(p, _)| p).collect();
        assert_eq!(
            mac_stale,
            [trailing_strm.clone(), orphan_strm.clone()]
                .into_iter()
                .collect()
        );
        assert_eq!(mac_res.local_only_metas.len(), 1);
        assert_eq!(mac_res.local_only_metas[0].local_path, orphan_meta);

        // Linux/Unix mode keeps strict case sensitivity so case-mismatched paths remain orphans.
        let mut unix_strms = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
        unix_strms.insert(&verbatim_expected_strm);
        unix_strms.insert(&trailing_expected_strm);
        let mut unix_metas = PathLookupSet::with_mode(PathLookupMode::CaseSensitive);
        unix_metas.insert(&case_expected_meta);
        let (unix_res, unix_cancelled) = SyncCoordinator::scan_orphan_files_blocking(
            &roots,
            &unix_strms,
            &unix_metas,
            &meta_exts,
            &ctrl,
        );
        assert!(!unix_cancelled);
        assert_eq!(unix_res.stale_strms.len(), 3);
        assert_eq!(unix_res.local_only_metas.len(), 2);
    }

    #[test]
    fn test_scan_orphan_files_blocking_windows_sanitized_trailing_entries_zero_churn() {
        use crate::path_utils::PathLookupMode;

        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("win_library");
        std::fs::create_dir_all(&root).unwrap();

        let mut validator = ScopedRootValidator::new(&root).unwrap();
        let strm_rel = "Mission: Impossible/Mr./Title /CON.mkv";
        let meta_rel = "Mission: Impossible/Mr./Title /NUL.nfo";
        let expected_strm = validator
            .target_strm_path_with_mode(strm_rel, true)
            .unwrap();
        let expected_meta = validator.safe_join_with_mode(meta_rel, true).unwrap();

        std::fs::create_dir_all(expected_strm.parent().unwrap()).unwrap();
        std::fs::write(
            &expected_strm,
            b"http://example.com/d/Mission%3A%20Impossible/Mr./Title%20/CON.mkv",
        )
        .unwrap();
        std::fs::write(&expected_meta, b"<movie/>").unwrap();

        let mut expected_strms = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
        expected_strms.insert(&expected_strm);
        let mut expected_metas = PathLookupSet::with_mode(PathLookupMode::WindowsCaseInsensitive);
        expected_metas.insert(&expected_meta);

        let roots = vec![(root.clone(), "/Drive/Library".to_string())];
        let meta_exts: HashSet<String> = [".nfo".to_string()].into_iter().collect();
        let ctrl = JobControl::new();

        // Repeated orphan scans against Windows-sanitized disk entries report zero stale removals.
        for _ in 0..2 {
            let (res, cancelled) = SyncCoordinator::scan_orphan_files_blocking(
                &roots,
                &expected_strms,
                &expected_metas,
                &meta_exts,
                &ctrl,
            );
            assert!(!cancelled);
            assert_eq!(res.expected_strm_count, 1);
            assert!(res.stale_strms.is_empty());
            assert!(res.local_only_metas.is_empty());
        }
    }

    #[tokio::test]
    async fn test_reconcile_local_only_metadata_preload_budget_and_cancellation() {
        let tmp = tempfile::tempdir().unwrap();
        let db = Database::open(&tmp.path().join("test.db")).unwrap();
        let gdrive = GoogleDriveHub::new("", 4.0).unwrap();
        let dispatcher = IntegrationDispatcher::new().unwrap();
        let coord = SyncCoordinator::new(db, gdrive, dispatcher);

        let root = tmp.path().join("strm_root");
        std::fs::create_dir_all(&root).unwrap();
        let small_nfo = root.join("small.nfo");
        std::fs::write(&small_nfo, b"<movie>ok</movie>").unwrap();
        let large_sup = root.join("large.sup");
        let f = std::fs::File::create(&large_sup).unwrap();
        f.set_len((crate::metadata_transfer::UPLOAD_PRELOAD_MAX_FILE_BYTES + 1024) as u64)
            .unwrap();
        drop(f);

        let mut task = make_orphan_test_task(&root);
        task.local_only_policy = MetaLocalOnlyPolicy::UploadToCloud;
        task.upload_meta_whitelist = ".nfo;.sup".into();
        let rules = FullSyncRules::from_task(&task);
        let snapshot = FullSyncSnapshot {
            maybe_drive: Some(DriveRecord {
                drive_id: "drv_1".into(),
                account_id: "acc_1".into(),
                watch_account_id: String::new(),
                pool_id: String::new(),
                pull_concurrency_mode: "auto".into(),
                pull_concurrency: 0,
                pull_stream_cap: 0,
                pull_calibrated_at: None,
                drive_name: "MediaDrive".into(),
                remark: String::new(),
                is_team_drive: true,
                start_page_token: "1".into(),
                watch_channel_id: String::new(),
                watch_resource_id: String::new(),
                watch_expiration: None,
                total_nodes: 1,
                last_full_sync_at: None,
                last_inc_sync_at: None,
            }),
            maybe_acc: Some(GoogleAccount {
                id: "acc_1".into(),
                name: "TestAcc".into(),
                email: "test@example.com".into(),
                auth_type: GoogleAuthType::OAuth,
                client_id: String::new(),
                client_secret: String::new(),
                refresh_token: String::new(),
                sa_private_key: String::new(),
                sa_project_id: String::new(),
                sa_token_uri: String::new(),
                qps_limit: None,
                enabled: true,
                read_only_lock: false,
                oauth_scopes: String::new(),
                created_at: Utc::now(),
            }),
            snapshot_start_page_token: None,
            preloaded_subtrees: Vec::new(),
        };

        let make_local_items = || {
            vec![
                LocalOnlyMetaItem {
                    local_path: small_nfo.clone(),
                    rel_path: "small.nfo".into(),
                    ext: ".nfo".into(),
                    cloud_path: "/MediaDrive".into(),
                },
                LocalOnlyMetaItem {
                    local_path: large_sup.clone(),
                    rel_path: "large.sup".into(),
                    ext: ".sup".into(),
                    cloud_path: "/MediaDrive".into(),
                },
            ]
        };

        // Small file is preloaded; oversized .sup exceeds per-file cap and falls back to None.
        let ctrl = Arc::new(JobControl::new());
        let ctx = FullSyncRunCtx {
            mode: SyncTriggerMode::FullTree,
            mode_label: "full_tree",
            friendly_action: "test",
            dry_run: false,
            duplicate_policy: DuplicateStrmPolicy::Skip,
            skip_empty_history: true,
            drive_lock_held: false,
            rules: &rules,
            task_job_id: "job_1",
            task_ctrl: &ctrl,
        };
        let mut state = make_run_state(&root, PathLookupSet::new(), PathLookupSet::new());
        state
            .folder_id_cache
            .insert("/MediaDrive".into(), Some("folder_root".into()));
        let mut pending_approval = None;
        coord
            .reconcile_local_only_metadata(
                &task,
                &ctx,
                &snapshot,
                make_local_items(),
                &mut pending_approval,
                &mut state,
            )
            .await
            .unwrap();

        assert!(!state.was_cancelled);
        assert_eq!(state.pending_local_meta_ups.len(), 2);
        let small_up = state
            .pending_local_meta_ups
            .iter()
            .find(|u| u.rel_path == "small.nfo")
            .unwrap();
        assert_eq!(
            small_up.preloaded_bytes.as_deref(),
            Some(b"<movie>ok</movie>".as_slice())
        );
        let large_up = state
            .pending_local_meta_ups
            .iter()
            .find(|u| u.rel_path == "large.sup")
            .unwrap();
        assert!(
            large_up.preloaded_bytes.is_none(),
            "oversized upload file should fall back to preloaded_bytes: None"
        );

        // Pre-cancelled JobControl aborts inside the preload loop without queuing uploads.
        let cancelled_ctrl = Arc::new(JobControl::new());
        cancelled_ctrl.cancel();
        let cancelled_ctx = FullSyncRunCtx {
            task_ctrl: &cancelled_ctrl,
            ..ctx
        };
        let mut cancelled_state = make_run_state(&root, PathLookupSet::new(), PathLookupSet::new());
        cancelled_state
            .folder_id_cache
            .insert("/MediaDrive".into(), Some("folder_root".into()));
        let mut cancelled_approval = None;
        coord
            .reconcile_local_only_metadata(
                &task,
                &cancelled_ctx,
                &snapshot,
                make_local_items(),
                &mut cancelled_approval,
                &mut cancelled_state,
            )
            .await
            .unwrap();

        assert!(cancelled_state.was_cancelled);
        assert!(cancelled_state.pending_local_meta_ups.is_empty());
    }
}
