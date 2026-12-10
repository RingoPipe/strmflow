use super::full_sync::PendingMetaDl;
use super::incremental::{PendingBroadcast, PendingTaskDownstream};
use super::locks::{lock_mutex_cancellable, lock_mutex_owned_cancellable};
use super::overlay::StagedTreeOverlay;
use super::pool::ResolvedReadPool;
use super::SyncCoordinator;
use crate::db::{BlockingReadDb, Database};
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
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use uuid::Uuid;
use walkdir::WalkDir;

struct FullSyncRules {
    strm_exts: HashSet<String>,
    meta_exts: HashSet<String>,
    upload_exts: HashSet<String>,
    exclude_kws: Vec<String>,
    min_bytes: i64,
}

impl FullSyncRules {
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

struct PreloadedSubtree {
    root_folder_id: String,
    items: Vec<(CloudNode, String)>,
}

struct FullSyncSnapshot {
    maybe_drive: Option<DriveRecord>,
    maybe_acc: Option<GoogleAccount>,
    preloaded_subtrees: Vec<Option<PreloadedSubtree>>,
}

struct FullSyncRunState {
    stats: SyncExecutionStats,
    was_cancelled: bool,
    scanned_entries_total: usize,
    last_progress_report: Instant,
    expected_strm_paths: HashSet<PathBuf>,
    expected_meta_paths: HashSet<PathBuf>,
    downstream_events: Vec<DownstreamChangeEvent>,
    extra_broadcasts: Vec<PendingBroadcast>,
    scanned_roots: Vec<(PathBuf, String)>,
    cached_read_pool: Option<ResolvedReadPool>,
}

struct FullLocalScanOutcome {
    was_cancelled: bool,
    scanned_entries_total: usize,
    last_progress_report: Instant,
    strm_created: usize,
    strm_updated: usize,
    meta_downloaded: usize,
    sample_actions: Vec<String>,
    errors: Vec<String>,
    downstream_events: Vec<DownstreamChangeEvent>,
    expected_strm_paths: HashSet<PathBuf>,
    expected_meta_paths: HashSet<PathBuf>,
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
    duplicate_conflicts_skipped: usize,
    duplicate_conflicts: Vec<DuplicateStrmConflict>,
    sample_actions: Vec<String>,
    errors: Vec<String>,
    downstream_events: Vec<DownstreamChangeEvent>,
    expected_strm_paths: HashSet<PathBuf>,
    expected_meta_paths: HashSet<PathBuf>,
    pending_meta_dls: Vec<PendingMetaDl>,
    pending_meta_ups: Vec<MetaUploadItem>,
}

struct OrphanScanResult {
    stale_strms: Vec<(PathBuf, PathBuf)>,
    local_only_metas: Vec<(PathBuf, String, String, String)>,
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
        mut task: SyncTask,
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
            expected_strm_paths: HashSet::new(),
            expected_meta_paths: HashSet::new(),
            downstream_events: Vec::new(),
            extra_broadcasts: Vec::new(),
            scanned_roots: Vec::new(),
            cached_read_pool: None,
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
        let _fs_guard = if !drive_lock_held && !task_strm_roots.is_empty() {
            Some(
                self.lock_for_strm_dirs_cancellable(&task_strm_roots, Some(&task_ctrl))
                    .await?,
            )
        } else {
            None
        };
        if !dry_run {
            tokio::fs::create_dir_all(&base_strm_root).await?;
        }

        let rules = FullSyncRules::from_task(&task);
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
            mode,
            dry_run,
            duplicate_policy,
            skip_empty_history,
            drive_lock_held,
            &base_strm_root,
            &rules,
            &mappings,
            &mut snapshot,
            &task_job_id,
            &task_ctrl,
            &mut state,
        )
        .await?;

        let orphans = self
            .scan_orphan_files(&task, &rules, &task_ctrl, &mut state)
            .await?;
        self.execute_or_guard_orphan_strms(
            &task,
            dry_run,
            drive_lock_held,
            orphans.stale_strms,
            &task_ctrl,
            &mut state,
        )
        .await?;
        self.reconcile_local_only_metadata(
            &task,
            &rules,
            dry_run,
            drive_lock_held,
            &snapshot,
            orphans.local_only_metas,
            &task_ctrl,
            &mut state,
        )
        .await?;

        state.stats.duration_ms = t0.elapsed().as_millis();
        self.finalize_full_sync_run(
            &mut task,
            cfg,
            mode,
            mode_label,
            friendly_action,
            dry_run,
            skip_empty_history,
            drive_lock_held,
            &task_ctrl,
            state,
        )
        .await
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
            preloaded_subtrees,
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

    #[allow(clippy::too_many_arguments)]
    async fn reconcile_full_sync_mappings(
        &self,
        task: &SyncTask,
        mode: SyncTriggerMode,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        skip_empty_history: bool,
        drive_lock_held: bool,
        base_strm_root: &Path,
        rules: &FullSyncRules,
        mappings: &[TaskFolderMapping],
        snapshot: &mut FullSyncSnapshot,
        task_job_id: &str,
        task_ctrl: &Arc<JobControl>,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        let drive_name_str = snapshot
            .maybe_drive
            .as_ref()
            .map(|d| d.drive_name.as_str())
            .unwrap_or("");

        for (m_idx, m) in mappings.iter().enumerate() {
            if task_ctrl.is_cancelled() {
                state.was_cancelled = true;
                break;
            }
            let m_strm_root = Self::resolve_mapping_strm_root(base_strm_root, &m.strm_sub_dir);
            if !dry_run {
                let root_to_create = m_strm_root.clone();
                tokio::task::spawn_blocking(move || std::fs::create_dir_all(&root_to_create))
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

            if mode == SyncTriggerMode::FullLocal {
                self.run_full_local_mapping_scan(
                    task,
                    &scoped_task,
                    &m_strm_root,
                    rules,
                    dry_run,
                    skip_empty_history,
                    task_job_id,
                    task_ctrl,
                    state,
                )
                .await?;
            } else {
                let drive = snapshot
                    .maybe_drive
                    .as_ref()
                    .ok_or_else(|| anyhow!("该任务未绑定 Google 网盘"))?;
                let acc = snapshot
                    .maybe_acc
                    .as_ref()
                    .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;
                let preloaded = snapshot
                    .preloaded_subtrees
                    .get_mut(m_idx)
                    .and_then(|slot| slot.take())
                    .ok_or_else(|| anyhow!("目录树快照缺失"))?;
                self.run_full_tree_mapping_reconcile(
                    task,
                    &scoped_task,
                    drive,
                    acc,
                    m,
                    &m_strm_root,
                    preloaded,
                    rules,
                    dry_run,
                    duplicate_policy,
                    drive_lock_held,
                    task_job_id,
                    task_ctrl,
                    state,
                )
                .await?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_full_local_mapping_scan(
        &self,
        task: &SyncTask,
        scoped_task: &SyncTask,
        m_strm_root: &Path,
        rules: &FullSyncRules,
        dry_run: bool,
        skip_empty_history: bool,
        task_job_id: &str,
        task_ctrl: &Arc<JobControl>,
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
            task_job_id,
            format!("正在扫描本地目录 {}...", mount_root.display()),
            state.scanned_entries_total,
            None,
        );

        let coord_bg = self.clone();
        let ctrl_bg = task_ctrl.clone();
        let job_id_bg = task_job_id.to_string();
        let task_name_bg = task.name.clone();
        let scoped_task_bg = scoped_task.clone();
        let m_strm_root_bg = m_strm_root.to_path_buf();
        let strm_exts_bg = rules.strm_exts.clone();
        let meta_exts_bg = rules.meta_exts.clone();
        let exclude_kws_bg = rules.exclude_kws.clone();
        let min_bytes = rules.min_bytes;
        let cur_scanned = state.scanned_entries_total;
        let cur_last_report = state.last_progress_report;
        let base_strm_created = state.stats.strm_created;
        let sample_room = 40usize.saturating_sub(state.stats.sample_actions.len());

        let scan_res = tokio::task::spawn_blocking(move || {
            Self::scan_full_local_blocking(
                &coord_bg,
                &ctrl_bg,
                &job_id_bg,
                &task_name_bg,
                &scoped_task_bg,
                &mount_root,
                &m_strm_root_bg,
                &strm_exts_bg,
                &meta_exts_bg,
                &exclude_kws_bg,
                min_bytes,
                dry_run,
                skip_empty_history,
                cur_scanned,
                cur_last_report,
                base_strm_created,
                sample_room,
            )
        })
        .await
        .map_err(|e| anyhow!("本地扫描任务异常: {}", e))??;

        state.was_cancelled = scan_res.was_cancelled;
        state.scanned_entries_total = scan_res.scanned_entries_total;
        state.last_progress_report = scan_res.last_progress_report;
        state.stats.strm_created += scan_res.strm_created;
        state.stats.strm_updated += scan_res.strm_updated;
        state.stats.meta_downloaded += scan_res.meta_downloaded;
        state.stats.sample_actions.extend(scan_res.sample_actions);
        state.stats.errors.extend(scan_res.errors);
        state.downstream_events.extend(scan_res.downstream_events);
        state
            .expected_strm_paths
            .extend(scan_res.expected_strm_paths);
        state
            .expected_meta_paths
            .extend(scan_res.expected_meta_paths);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_full_local_blocking(
        coord: &SyncCoordinator,
        ctrl: &JobControl,
        job_id: &str,
        task_name: &str,
        scoped_task: &SyncTask,
        mount_root: &Path,
        m_strm_root: &Path,
        strm_exts: &HashSet<String>,
        meta_exts: &HashSet<String>,
        exclude_kws: &[String],
        min_bytes: i64,
        dry_run: bool,
        skip_empty_history: bool,
        mut cur_scanned: usize,
        mut cur_last_report: Instant,
        base_strm_created: usize,
        sample_room: usize,
    ) -> Result<FullLocalScanOutcome> {
        if !mount_root.exists() {
            bail!(
                "本地扫描模式要求有效的挂载源目录，当前 '{}' 不存在",
                scoped_task.local_mount_root
            );
        }
        let mut local_cancelled = false;
        let mut local_strm_created = 0usize;
        let mut local_strm_updated = 0usize;
        let mut local_meta_downloaded = 0usize;
        let mut local_sample_actions: Vec<String> = Vec::new();
        let mut local_errors: Vec<String> = Vec::new();
        let mut local_downstream_events: Vec<DownstreamChangeEvent> = Vec::new();
        let mut local_expected_strm_paths: HashSet<PathBuf> = HashSet::new();
        let mut local_expected_meta_paths: HashSet<PathBuf> = HashSet::new();

        for entry in WalkDir::new(mount_root).into_iter().flatten() {
            if ctrl.is_cancelled() {
                local_cancelled = true;
                break;
            }
            cur_scanned += 1;
            if cur_scanned.is_multiple_of(250)
                || cur_last_report.elapsed() >= Duration::from_secs(3)
            {
                cur_last_report = Instant::now();
                let phase_msg = format!(
                    "已扫描 {} 项（新建 {} STRM）",
                    cur_scanned,
                    base_strm_created + local_strm_created
                );
                coord.update_job_progress(job_id, phase_msg.clone(), cur_scanned, None);
                if !skip_empty_history {
                    coord.emit_log(
                        "INFO",
                        "TaskSync",
                        format!("任务 '{}' 本地扫描进度：{}", task_name, phase_msg),
                    );
                }
            }
            if !entry.file_type().is_file() {
                continue;
            }
            let full_src = entry.path();
            let Ok(rel_os) = full_src.strip_prefix(mount_root) else {
                continue;
            };
            let rel_path = rel_os.to_string_lossy().replace('\\', "/");
            if is_excluded_by_keywords(&rel_path, exclude_kws)
                || (scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
            {
                continue;
            }
            let fname = entry.file_name().to_string_lossy();
            let ext = file_ext_lower(&fname);
            let fsize = entry.metadata().map(|md| md.len() as i64).unwrap_or(0);

            if strm_exts.contains(&ext) {
                if fsize > 0 && fsize < min_bytes {
                    continue;
                }
                let sp = match target_strm_file_path(m_strm_root, &rel_path) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe STRM path in local full sync");
                        local_errors.push(format!("{}: {}", rel_path, e));
                        continue;
                    }
                };
                local_expected_strm_paths.insert(sp.clone());
                let link = build_strm_content(scoped_task, &full_src.to_string_lossy(), &rel_path);
                match write_strm_if_changed(&sp, &link, scoped_task.force_overwrite_strm, dry_run)?
                {
                    StrmWriteOutcome::Created => {
                        local_strm_created += 1;
                        if local_sample_actions.len() < sample_room {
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
                    StrmWriteOutcome::Updated => local_strm_updated += 1,
                    StrmWriteOutcome::Unchanged => {}
                }
            } else if meta_exts.contains(&ext) {
                let copied = Self::reconcile_full_local_meta_file(
                    scoped_task,
                    m_strm_root,
                    &rel_path,
                    full_src,
                    &entry,
                    fsize,
                    dry_run,
                    &mut local_expected_meta_paths,
                    &mut local_errors,
                )?;
                if copied {
                    local_meta_downloaded += 1;
                }
            }
        }

        Ok(FullLocalScanOutcome {
            was_cancelled: local_cancelled,
            scanned_entries_total: cur_scanned,
            last_progress_report: cur_last_report,
            strm_created: local_strm_created,
            strm_updated: local_strm_updated,
            meta_downloaded: local_meta_downloaded,
            sample_actions: local_sample_actions,
            errors: local_errors,
            downstream_events: local_downstream_events,
            expected_strm_paths: local_expected_strm_paths,
            expected_meta_paths: local_expected_meta_paths,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn reconcile_full_local_meta_file(
        scoped_task: &SyncTask,
        m_strm_root: &Path,
        rel_path: &str,
        full_src: &Path,
        entry: &walkdir::DirEntry,
        fsize: i64,
        dry_run: bool,
        expected_meta_paths: &mut HashSet<PathBuf>,
        errors: &mut Vec<String>,
    ) -> Result<bool> {
        let dst_meta = match Self::join_rel(m_strm_root, rel_path) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe metadata path in local full sync");
                errors.push(format!("{}: {}", rel_path, e));
                return Ok(false);
            }
        };
        expected_meta_paths.insert(dst_meta.clone());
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
            scoped_task,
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
            if !dry_run {
                if let Some(p) = dst_meta.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::copy(full_src, &dst_meta)?;
            }
            return Ok(true);
        }
        Ok(false)
    }

    fn build_subtree_duplicate_index(
        subtree_items: &[(CloudNode, String)],
    ) -> SubtreeDuplicateIndex {
        let mut parent_of: HashMap<String, String> = HashMap::with_capacity(subtree_items.len());
        let mut dir_groups: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
        let mut file_groups: HashMap<(String, String), Vec<(String, String)>> = HashMap::new();
        for (n, rp) in subtree_items {
            parent_of.insert(n.id.clone(), n.parent_id.clone());
            let key = (
                n.parent_id.clone(),
                Database::sanitize_drive_segment(&n.name),
            );
            if n.is_dir {
                dir_groups
                    .entry(key)
                    .or_default()
                    .push((n.id.clone(), rp.clone()));
            } else {
                file_groups
                    .entry(key)
                    .or_default()
                    .push((n.id.clone(), rp.clone()));
            }
        }
        let mut dup_dir_by_id: HashMap<String, (String, usize)> = HashMap::new();
        for entries in dir_groups.values() {
            if entries.len() > 1 {
                let cnt = entries.len();
                for (id, rp) in entries {
                    dup_dir_by_id.insert(id.clone(), (rp.clone(), cnt));
                }
            }
        }
        let mut dup_file_by_id: HashMap<String, (String, usize)> = HashMap::new();
        for entries in file_groups.values() {
            if entries.len() > 1 {
                let cnt = entries.len();
                for (id, rp) in entries {
                    dup_file_by_id.insert(id.clone(), (rp.clone(), cnt));
                }
            }
        }
        SubtreeDuplicateIndex {
            parent_of,
            dup_dir_by_id,
            dup_file_by_id,
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_full_tree_mapping_reconcile(
        &self,
        task: &SyncTask,
        scoped_task: &SyncTask,
        drive: &DriveRecord,
        acc: &GoogleAccount,
        mapping: &TaskFolderMapping,
        m_strm_root: &Path,
        preloaded: PreloadedSubtree,
        rules: &FullSyncRules,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        drive_lock_held: bool,
        task_job_id: &str,
        task_ctrl: &Arc<JobControl>,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        let monitor_prefix = Self::normalize_monitor_prefix(&drive.drive_name, &mapping.cloud_path);
        let subtree_total = preloaded.items.len();
        self.update_job_progress(
            task_job_id,
            format!("正在对账 {} 个目录树节点...", subtree_total),
            0,
            Some(subtree_total),
        );

        let dup_index = Self::build_subtree_duplicate_index(&preloaded.items);
        let coord_bg = self.clone();
        let ctrl_bg = task_ctrl.clone();
        let job_id_bg = task_job_id.to_string();
        let scoped_task_bg = scoped_task.clone();
        let m_strm_root_bg = m_strm_root.to_path_buf();
        let strm_exts_bg = rules.strm_exts.clone();
        let meta_exts_bg = rules.meta_exts.clone();
        let upload_exts_bg = rules.upload_exts.clone();
        let exclude_kws_bg = rules.exclude_kws.clone();
        let min_bytes = rules.min_bytes;
        let base_strm_created = state.stats.strm_created;
        let sample_room = 40usize.saturating_sub(state.stats.sample_actions.len());
        let conflict_room = 200usize.saturating_sub(state.stats.duplicate_conflicts.len());
        let exp_strms_bg = std::mem::take(&mut state.expected_strm_paths);
        let exp_metas_bg = std::mem::take(&mut state.expected_meta_paths);

        let reconcile = tokio::task::spawn_blocking(move || {
            Self::reconcile_full_tree_blocking(
                &coord_bg,
                &ctrl_bg,
                &job_id_bg,
                &scoped_task_bg,
                &m_strm_root_bg,
                &monitor_prefix,
                &preloaded.root_folder_id,
                preloaded.items,
                &dup_index,
                &strm_exts_bg,
                &meta_exts_bg,
                &upload_exts_bg,
                &exclude_kws_bg,
                min_bytes,
                dry_run,
                duplicate_policy,
                base_strm_created,
                sample_room,
                conflict_room,
                exp_strms_bg,
                exp_metas_bg,
            )
        })
        .await
        .map_err(|e| anyhow!("目录树对账任务异常: {}", e))??;

        state.was_cancelled = reconcile.was_cancelled;
        state.stats.strm_created += reconcile.strm_created;
        state.stats.strm_updated += reconcile.strm_updated;
        state.stats.meta_downloaded += reconcile.meta_downloaded;
        state.stats.meta_uploaded += reconcile.meta_uploaded;
        state.stats.duplicate_conflicts_skipped += reconcile.duplicate_conflicts_skipped;
        state
            .stats
            .duplicate_conflicts
            .extend(reconcile.duplicate_conflicts);
        state.stats.sample_actions.extend(reconcile.sample_actions);
        state.stats.errors.extend(reconcile.errors);
        state.downstream_events.extend(reconcile.downstream_events);
        state.expected_strm_paths = reconcile.expected_strm_paths;
        state.expected_meta_paths = reconcile.expected_meta_paths;

        if !state.was_cancelled && !reconcile.pending_meta_dls.is_empty() {
            if state.cached_read_pool.is_none() {
                state.cached_read_pool =
                    Some(self.resolve_drive_read_pool_cached(drive, acc).await);
            }
            let read_pool = state.cached_read_pool.as_ref().expect("cached read pool");
            let dl_outcome = self
                .run_concurrent_meta_downloads(
                    reconcile.pending_meta_dls,
                    &drive.drive_id,
                    read_pool,
                    scoped_task.num_threads,
                    scoped_task.meta_download_cap,
                    Some(task_job_id),
                    Some(task_ctrl),
                )
                .await;
            state.was_cancelled = dl_outcome.was_cancelled;
            state.stats.meta_downloaded += dl_outcome.downloaded;
            state.stats.errors.extend(dl_outcome.errors);
            state
                .downstream_events
                .extend(dl_outcome.events.into_iter().flatten());
        }

        if !state.was_cancelled && !reconcile.pending_meta_ups.is_empty() {
            self.upload_pending_metadata_batch(
                task,
                drive,
                acc,
                reconcile.pending_meta_ups,
                scoped_task.meta_upload_streams,
                scoped_task.meta_upload_cap,
                drive_lock_held,
                task_ctrl,
                "元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）",
                false,
                &mut state.stats,
                Some(&mut state.was_cancelled),
            )
            .await?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn reconcile_full_tree_blocking(
        coord: &SyncCoordinator,
        ctrl: &JobControl,
        job_id: &str,
        scoped_task: &SyncTask,
        m_strm_root: &Path,
        monitor_prefix: &str,
        root_folder_id: &str,
        subtree_items: Vec<(CloudNode, String)>,
        dup_index: &SubtreeDuplicateIndex,
        strm_exts: &HashSet<String>,
        meta_exts: &HashSet<String>,
        upload_exts: &HashSet<String>,
        exclude_kws: &[String],
        min_bytes: i64,
        dry_run: bool,
        duplicate_policy: DuplicateStrmPolicy,
        base_strm_created: usize,
        sample_room: usize,
        conflict_room: usize,
        mut exp_strms: HashSet<PathBuf>,
        mut exp_metas: HashSet<PathBuf>,
    ) -> Result<FullTreeReconcileOutcome> {
        let subtree_total = subtree_items.len();
        let mut local_cancelled = false;
        let mut local_strm_created = 0usize;
        let mut local_strm_updated = 0usize;
        let mut local_meta_downloaded = 0usize;
        let mut local_meta_uploaded = 0usize;
        let mut local_dup_skipped = 0usize;
        let mut local_dup_conflicts: Vec<DuplicateStrmConflict> = Vec::new();
        let mut local_sample_actions: Vec<String> = Vec::new();
        let mut local_errors: Vec<String> = Vec::new();
        let mut local_downstream_events: Vec<DownstreamChangeEvent> = Vec::new();
        let mut pending_meta_dls: Vec<PendingMetaDl> = Vec::new();
        let mut pending_meta_ups: Vec<MetaUploadItem> = Vec::new();

        for (idx, (node, rel_path)) in subtree_items.into_iter().enumerate() {
            if ctrl.is_cancelled() {
                local_cancelled = true;
                break;
            }
            if (idx + 1).is_multiple_of(300) {
                coord.update_job_progress(
                    job_id,
                    format!(
                        "已对账 {}/{} 个节点（新建 {} STRM）",
                        idx + 1,
                        subtree_total,
                        base_strm_created + local_strm_created
                    ),
                    idx + 1,
                    Some(subtree_total),
                );
            }
            if node.is_dir
                || is_excluded_by_keywords(&rel_path, exclude_kws)
                || (scoped_task.skip_bdmv_fragments && is_bdmv_or_dvd_fragment(&rel_path))
            {
                continue;
            }
            let full_cp = format!("{}/{}", monitor_prefix.trim_end_matches('/'), rel_path);
            let ext = file_ext_lower(&node.name);
            if strm_exts.contains(&ext) {
                if node.size > 0 && node.size < min_bytes {
                    continue;
                }
                let sp = match target_strm_file_path(m_strm_root, &rel_path) {
                    Ok(p) => p,
                    Err(e) => {
                        tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe STRM path in cloud full sync");
                        local_errors.push(format!("{}: {}", rel_path, e));
                        continue;
                    }
                };
                if !exp_strms.insert(sp.clone()) {
                    continue;
                }
                if Self::should_skip_duplicate_conflict(
                    &node,
                    &rel_path,
                    &sp,
                    root_folder_id,
                    dup_index,
                    duplicate_policy,
                    conflict_room,
                    sample_room,
                    &mut local_dup_conflicts,
                    &mut local_sample_actions,
                ) {
                    local_dup_skipped += 1;
                    continue;
                }
                let link = build_strm_content(scoped_task, &full_cp, &rel_path);
                match write_strm_if_changed(&sp, &link, scoped_task.force_overwrite_strm, dry_run)?
                {
                    StrmWriteOutcome::Created => {
                        local_strm_created += 1;
                        if local_sample_actions.len() < sample_room {
                            local_sample_actions.push(format!("[+STRM] {}", rel_path));
                        }
                        local_downstream_events.push(DownstreamChangeEvent {
                            action: "create".into(),
                            media_kind: "strm".into(),
                            is_dir: false,
                            cloud_rel_path: full_cp,
                            local_path: sp.to_string_lossy().to_string(),
                            file_size: node.size,
                        });
                    }
                    StrmWriteOutcome::Updated => local_strm_updated += 1,
                    StrmWriteOutcome::Unchanged => {}
                }
            } else if meta_exts.contains(&ext) {
                Self::reconcile_full_tree_meta_item(
                    scoped_task,
                    m_strm_root,
                    node,
                    full_cp,
                    rel_path,
                    &ext,
                    upload_exts,
                    dry_run,
                    sample_room,
                    &mut exp_metas,
                    &mut local_meta_downloaded,
                    &mut local_meta_uploaded,
                    &mut local_sample_actions,
                    &mut local_errors,
                    &mut pending_meta_dls,
                    &mut pending_meta_ups,
                );
            }
        }

        Ok(FullTreeReconcileOutcome {
            was_cancelled: local_cancelled,
            strm_created: local_strm_created,
            strm_updated: local_strm_updated,
            meta_downloaded: local_meta_downloaded,
            meta_uploaded: local_meta_uploaded,
            duplicate_conflicts_skipped: local_dup_skipped,
            duplicate_conflicts: local_dup_conflicts,
            sample_actions: local_sample_actions,
            errors: local_errors,
            downstream_events: local_downstream_events,
            expected_strm_paths: exp_strms,
            expected_meta_paths: exp_metas,
            pending_meta_dls,
            pending_meta_ups,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn should_skip_duplicate_conflict(
        node: &CloudNode,
        rel_path: &str,
        sp: &Path,
        root_folder_id: &str,
        dup_index: &SubtreeDuplicateIndex,
        duplicate_policy: DuplicateStrmPolicy,
        conflict_room: usize,
        sample_room: usize,
        local_dup_conflicts: &mut Vec<DuplicateStrmConflict>,
        local_sample_actions: &mut Vec<String>,
    ) -> bool {
        let mut dup_reason: Option<(&'static str, String, usize)> = None;
        let mut cur_parent = node.parent_id.as_str();
        let mut hop_guard = 0usize;
        while !cur_parent.is_empty() && cur_parent != root_folder_id && hop_guard < 64 {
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
        let skipped = duplicate_policy == DuplicateStrmPolicy::Skip;
        if local_dup_conflicts.len() < conflict_room {
            local_dup_conflicts.push(DuplicateStrmConflict {
                rel_path: rel_path.to_string(),
                conflict_kind: kind.to_string(),
                conflict_target: target,
                duplicate_count: count,
                skipped,
            });
        }
        if skipped && local_sample_actions.len() < sample_room {
            local_sample_actions.push(format!("[跳过重名冲突] {}", rel_path));
        }
        skipped
    }

    #[allow(clippy::too_many_arguments)]
    fn reconcile_full_tree_meta_item(
        scoped_task: &SyncTask,
        m_strm_root: &Path,
        node: CloudNode,
        full_cp: String,
        rel_path: String,
        ext: &str,
        upload_exts: &HashSet<String>,
        dry_run: bool,
        sample_room: usize,
        exp_metas: &mut HashSet<PathBuf>,
        local_meta_downloaded: &mut usize,
        local_meta_uploaded: &mut usize,
        local_sample_actions: &mut Vec<String>,
        local_errors: &mut Vec<String>,
        pending_meta_dls: &mut Vec<PendingMetaDl>,
        pending_meta_ups: &mut Vec<MetaUploadItem>,
    ) {
        let dst_meta = match Self::join_rel(m_strm_root, &rel_path) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(rel = %rel_path, error = %e, "Skipping unsafe metadata path in cloud full sync");
                local_errors.push(format!("{}: {}", rel_path, e));
                return;
            }
        };
        if !exp_metas.insert(dst_meta.clone()) {
            return;
        }
        let local_exists = dst_meta.exists();
        let same_content = if !local_exists {
            false
        } else if !node.md5_checksum.is_empty() {
            compute_file_md5(&dst_meta)
                .map(|m| m.eq_ignore_ascii_case(&node.md5_checksum))
                .unwrap_or(false)
        } else {
            dst_meta.metadata().map(|md| md.len() as i64).unwrap_or(-1) == node.size
        };
        let local_mtime = dst_meta
            .metadata()
            .and_then(|md| md.modified())
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64)
            .unwrap_or(0);
        let can_upload = upload_exts.contains(ext) && !is_stream_tech_cache(&node.name);
        let dec = evaluate_alive_metadata(
            scoped_task,
            AliveMetaInput {
                cloud_exists: true,
                local_exists,
                same_content,
                cloud_mtime: node.modified_time,
                local_mtime,
                cloud_explicitly_deleted_event: false,
                allowed_for_upload: can_upload,
            },
        );
        match dec {
            AliveMetaDecision::DownloadFromCloud | AliveMetaDecision::OverwriteLocalFromCloud => {
                if dry_run {
                    *local_meta_downloaded += 1;
                    if local_sample_actions.len() < sample_room {
                        local_sample_actions.push(format!("[+元数据] {}", rel_path));
                    }
                } else {
                    let use_local_mount = scoped_task.meta_download_source
                        == MetaDownloadSource::LocalMount
                        && !scoped_task.local_mount_root.trim().is_empty();
                    pending_meta_dls.push(PendingMetaDl {
                        node,
                        full_cp,
                        rel_path,
                        dst: dst_meta,
                        local_mount_root: scoped_task.local_mount_root.clone(),
                        use_local_mount,
                        is_overwrite: dec == AliveMetaDecision::OverwriteLocalFromCloud,
                    });
                }
            }
            AliveMetaDecision::UploadOverwriteToCloud => {
                if dry_run {
                    *local_meta_uploaded += 1;
                } else {
                    pending_meta_ups.push(MetaUploadItem {
                        drive_id: node.drive_id.clone(),
                        parent_id: node.parent_id.clone(),
                        existing_file_id: Some(node.id.clone()),
                        file_name: node.name.clone(),
                        rel_path,
                        src: dst_meta,
                    });
                }
            }
            _ => {}
        }
    }

    /// Shared helper for uploading pending metadata batches (used by both FullTree overwrite
    /// uploads and local-only new metadata uploads) and committing uploaded nodes under `drive_locks`.
    #[allow(clippy::too_many_arguments)]
    async fn upload_pending_metadata_batch(
        &self,
        task: &SyncTask,
        drive: &DriveRecord,
        acc: &GoogleAccount,
        items: Vec<MetaUploadItem>,
        meta_upload_streams: usize,
        meta_upload_cap: usize,
        drive_lock_held: bool,
        task_ctrl: &Arc<JobControl>,
        empty_pool_error: &str,
        record_sample_actions: bool,
        stats: &mut SyncExecutionStats,
        was_cancelled: Option<&mut bool>,
    ) -> Result<()> {
        let (w_accts, w_pkey, w_strat, w_cd) =
            self.resolve_drive_write_pool(drive, acc, None, false).await;
        if w_accts.is_empty() {
            stats.errors.push(empty_pool_error.to_string());
            return Ok(());
        }
        let up_conc = Self::resolve_meta_upload_streams(
            meta_upload_streams,
            w_accts.len(),
            meta_upload_cap,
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
                    control: Some(task_ctrl.clone()),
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
            if record_sample_actions && stats.sample_actions.len() < 40 {
                stats.sample_actions.push(format!("[上传元数据] {}", rel_s));
            }
            uploaded_nodes.push(up_node);
        }
        for (_rel, err) in up_outcome.errors {
            stats.errors.push(err);
        }
        if !uploaded_nodes.is_empty() {
            let _commit_guard = if !task.drive_id.is_empty() && !drive_lock_held {
                let lock = self.lock_for_drive(&task.drive_id);
                Some(lock_mutex_owned_cancellable(lock, Some(task_ctrl)).await?)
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
        // CRITICAL: Never run orphan cleanup if cancelled midway, otherwise un-scanned
        // existing STRMs would be falsely treated as orphans and deleted!
        if state.was_cancelled {
            self.record_cancelled_orphan_skip(task, &mut state.stats);
            return Ok(OrphanScanResult {
                stale_strms: Vec::new(),
                local_only_metas: Vec::new(),
            });
        }

        let roots_bg = state.scanned_roots.clone();
        let exp_strms_bg = state.expected_strm_paths.clone();
        let exp_metas_bg = state.expected_meta_paths.clone();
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
                stale_strms: Vec::new(),
                local_only_metas: Vec::new(),
            });
        }
        Ok(scan_result)
    }

    fn scan_orphan_files_blocking(
        roots: &[(PathBuf, String)],
        expected_strms: &HashSet<PathBuf>,
        expected_metas: &HashSet<PathBuf>,
        meta_exts: &HashSet<String>,
        ctrl: &JobControl,
    ) -> (OrphanScanResult, bool) {
        let mut stale_strms: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut local_only_metas: Vec<(PathBuf, String, String, String)> = Vec::new();
        let mut cancelled = false;
        for (m_strm_root, m_cloud_path) in roots {
            if ctrl.is_cancelled() {
                cancelled = true;
                break;
            }
            if !m_strm_root.exists() {
                continue;
            }
            for entry in WalkDir::new(m_strm_root).into_iter().flatten() {
                if ctrl.is_cancelled() {
                    cancelled = true;
                    break;
                }
                if !entry.file_type().is_file() {
                    continue;
                }
                let p = entry.path().to_path_buf();
                let fname = entry.file_name().to_string_lossy();
                let ext = file_ext_lower(&fname);
                if ext == ".strm" && !expected_strms.contains(&p) {
                    stale_strms.push((p, m_strm_root.clone()));
                } else if meta_exts.contains(&ext) && !expected_metas.contains(&p) {
                    if let Ok(rel_os) = p.strip_prefix(m_strm_root) {
                        let rel_s = rel_os.to_string_lossy().replace('\\', "/");
                        local_only_metas.push((p, rel_s, ext, m_cloud_path.clone()));
                    }
                }
            }
            if cancelled {
                break;
            }
        }
        (
            OrphanScanResult {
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
        dry_run: bool,
        drive_lock_held: bool,
        stale_strms: Vec<(PathBuf, PathBuf)>,
        task_ctrl: &Arc<JobControl>,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        let total_existing = state.expected_strm_paths.len() + stale_strms.len();
        let cb_reason = if dry_run || state.was_cancelled {
            None
        } else {
            Self::should_trigger_circuit_breaker(
                task.circuit_breaker_enabled,
                task.max_delete_count,
                task.max_delete_ratio,
                stale_strms.len(),
                state.stats.strm_created,
                total_existing,
            )
        };

        if let Some(reason) = cb_reason {
            let batch = PendingApprovalBatch {
                id: Uuid::new_v4().to_string(),
                task_id: task.id.clone(),
                task_name: task.name.clone(),
                created_at: Utc::now(),
                reason,
                delete_strm_paths: stale_strms
                    .iter()
                    .map(|(p, _)| p.to_string_lossy().to_string())
                    .collect(),
                delete_folder_paths: Vec::new(),
            };
            if !task.drive_id.is_empty() && !drive_lock_held {
                let lock = self.lock_for_drive(&task.drive_id);
                let _guard = lock_mutex_cancellable(&lock, Some(task_ctrl)).await?;
                self.db.save_pending_approval(&batch).await?;
            } else {
                self.db.save_pending_approval(&batch).await?;
            }
            state.stats.circuit_breaker_triggered = true;
            state.stats.pending_approval_id = Some(batch.id);
            self.emit_log("WARN", "DeleteGuard", &batch.reason);
            state.extra_broadcasts.push(PendingBroadcast {
                event_kind: "circuit_breaker".into(),
                title: "StrmFlow 全量同步删除阈值告警".into(),
                body: batch.reason.clone(),
            });
            return Ok(());
        }

        if stale_strms.is_empty() {
            return Ok(());
        }

        let enable_gc = task.enable_paired_orphan_gc;
        let protect_subs = task.protect_subtitles_on_delete;
        let clean_empty = task.clean_empty_folders;
        let sample_room = 40usize.saturating_sub(state.stats.sample_actions.len());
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
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn reconcile_local_only_metadata(
        &self,
        task: &SyncTask,
        rules: &FullSyncRules,
        dry_run: bool,
        drive_lock_held: bool,
        snapshot: &FullSyncSnapshot,
        local_only_metas: Vec<(PathBuf, String, String, String)>,
        task_ctrl: &Arc<JobControl>,
        state: &mut FullSyncRunState,
    ) -> Result<()> {
        let mut pending_local_uploads: Vec<MetaUploadItem> = Vec::new();
        let mut local_metas_to_delete: Vec<(PathBuf, String)> = Vec::new();

        let existing_local_only_metas = if local_only_metas.is_empty() {
            Vec::new()
        } else {
            tokio::task::spawn_blocking(move || {
                local_only_metas
                    .into_iter()
                    .filter(|(lp, _, _, _)| lp.exists())
                    .collect::<Vec<_>>()
            })
            .await
            .map_err(|e| anyhow!("检查本地多余元数据状态任务异常: {}", e))?
        };

        for (lp, rel_s, ext, m_cloud_path) in existing_local_only_metas {
            let can_upload = rules.upload_exts.contains(&ext) && !is_stream_tech_cache(&rel_s);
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
                    local_metas_to_delete.push((lp, rel_s));
                }
                AliveMetaDecision::UploadNewToCloud => {
                    self.stage_local_only_meta_upload(
                        snapshot,
                        lp,
                        rel_s,
                        &m_cloud_path,
                        dry_run,
                        &mut state.stats,
                        &mut pending_local_uploads,
                    )
                    .await;
                }
                _ => {}
            }
        }

        if !local_metas_to_delete.is_empty() {
            let sample_room = 40usize.saturating_sub(state.stats.sample_actions.len());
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

        if !state.was_cancelled && !pending_local_uploads.is_empty() {
            if let (Some(ref drive), Some(ref acc)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) {
                self.upload_pending_metadata_batch(
                    task,
                    drive,
                    acc,
                    pending_local_uploads,
                    task.meta_upload_streams,
                    task.meta_upload_cap,
                    drive_lock_held,
                    task_ctrl,
                    "本地新增元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）",
                    true,
                    &mut state.stats,
                    None,
                )
                .await?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    async fn stage_local_only_meta_upload(
        &self,
        snapshot: &FullSyncSnapshot,
        lp: PathBuf,
        rel_s: String,
        m_cloud_path: &str,
        dry_run: bool,
        stats: &mut SyncExecutionStats,
        pending_local_uploads: &mut Vec<MetaUploadItem>,
    ) {
        let (Some(ref drive), Some(_)) = (&snapshot.maybe_drive, &snapshot.maybe_acc) else {
            return;
        };
        let parent_rel = Path::new(&rel_s)
            .parent()
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_default();
        let full_parent_cp = if parent_rel.is_empty() {
            m_cloud_path.to_string()
        } else {
            format!("{}/{}", m_cloud_path.trim_end_matches('/'), parent_rel)
        };
        let Ok(Some(parent_fid)) = self
            .db
            .find_folder_id_by_path(&drive.drive_id, &full_parent_cp)
            .await
        else {
            return;
        };
        if dry_run {
            stats.meta_uploaded += 1;
            if stats.sample_actions.len() < 40 {
                stats.sample_actions.push(format!("[拟上传] {}", rel_s));
            }
        } else {
            let fname = lp
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_default();
            pending_local_uploads.push(MetaUploadItem {
                drive_id: drive.drive_id.clone(),
                parent_id: parent_fid,
                existing_file_id: None,
                file_name: fname,
                rel_path: rel_s,
                src: lp,
            });
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn finalize_full_sync_run(
        &self,
        task: &mut SyncTask,
        cfg: AppConfig,
        mode: SyncTriggerMode,
        mode_label: &str,
        friendly_action: &str,
        dry_run: bool,
        skip_empty_history: bool,
        drive_lock_held: bool,
        task_ctrl: &Arc<JobControl>,
        state: FullSyncRunState,
    ) -> Result<(SyncExecutionStats, Option<PendingTaskDownstream>)> {
        let stats = state.stats;
        if !dry_run && stats.duplicate_conflicts_skipped > 0 {
            self.emit_log(
                "WARN",
                "DuplicateGuard",
                format!(
                    "任务 '{}' 树同步检测到 {} 个 STRM 位于云端重名目录/重名文件下，已自动跳过生成（请前往「网盘与目录树 → 重名检测与整合」合并后再同步，或按需强制生成）",
                    task.name, stats.duplicate_conflicts_skipped
                ),
            );
        }

        if dry_run {
            return Ok((stats, None));
        }

        let has_effective_activity = stats.strm_created > 0
            || stats.strm_updated > 0
            || stats.strm_deleted > 0
            || stats.folders_fast_deleted > 0
            || stats.meta_downloaded > 0
            || stats.meta_uploaded > 0
            || stats.meta_deleted_or_gc > 0
            || stats.duplicate_conflicts_skipped > 0
            || stats.circuit_breaker_triggered
            || !stats.errors.is_empty();

        if !skip_empty_history || has_effective_activity {
            self.persist_full_sync_status_and_events(
                task,
                mode,
                mode_label,
                friendly_action,
                drive_lock_held,
                state.was_cancelled,
                task_ctrl,
                &stats,
            )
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

    #[allow(clippy::too_many_arguments)]
    async fn persist_full_sync_status_and_events(
        &self,
        task: &mut SyncTask,
        mode: SyncTriggerMode,
        mode_label: &str,
        friendly_action: &str,
        drive_lock_held: bool,
        was_cancelled: bool,
        task_ctrl: &Arc<JobControl>,
        stats: &SyncExecutionStats,
    ) -> Result<()> {
        task.last_run_at = Some(Utc::now());
        task.last_status = if was_cancelled {
            format!(
                "{} (已手动停止): +{} / -0 STRM ({}ms)",
                mode_label, stats.strm_created, stats.duration_ms
            )
        } else if stats.duplicate_conflicts_skipped > 0 {
            format!(
                "{}: +{} / -{} STRM, 跳过重名冲突 {} ({}ms)",
                mode_label,
                stats.strm_created,
                stats.strm_deleted,
                stats.duplicate_conflicts_skipped,
                stats.duration_ms
            )
        } else {
            format!(
                "{}: +{} / -{} STRM ({}ms)",
                mode_label, stats.strm_created, stats.strm_deleted, stats.duration_ms
            )
        };
        {
            let _commit_guard = if !task.drive_id.is_empty() && !drive_lock_held {
                let lock = self.lock_for_drive(&task.drive_id);
                if was_cancelled {
                    tokio::time::timeout(Duration::from_millis(250), lock.lock_owned())
                        .await
                        .ok()
                } else {
                    Some(lock_mutex_owned_cancellable(lock, Some(task_ctrl)).await?)
                }
            } else {
                None
            };
            let task_to_save = task.clone();
            let stats_to_save = stats.clone();
            let _ = self
                .db
                .run_blocking_write(move |db| {
                    let _ = db.upsert_task(&task_to_save);
                    let _ = db.append_history(&stats_to_save);
                    Ok(())
                })
                .await;
        }

        let sync_mode = match mode {
            SyncTriggerMode::FullTree => "full_tree",
            SyncTriggerMode::FullLocal => "full_local",
            SyncTriggerMode::IncrementalApi => "incremental",
            SyncTriggerMode::RealtimeWebhook => "realtime_webhook",
        };
        let outcome = if !stats.errors.is_empty() {
            "error"
        } else {
            "success"
        };
        crate::metrics::record_sync_run(sync_mode, outcome, stats.duration_ms as f64 / 1000.0);
        self.emit_log(
            "SUCCESS",
            "TaskSync",
            format!(
                "任务 '{}' 「{}」完成：+{} / -{} STRM，元数据 +{}/-{}，耗时 {}ms",
                task.name,
                friendly_action,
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
                "mode": mode_label,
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
            summary_title: "StrmFlow 全量同步报告".into(),
            broadcast_event: "sync_task".into(),
            broadcast_title: "StrmFlow 同步任务完成".into(),
            stats: stats.clone(),
            extra_broadcasts,
        })
    }
}
