use super::full_sync::PendingMetaDl;
use super::incremental::{PendingBroadcast, PendingTaskDownstream};
use super::locks::{lock_mutex_cancellable, lock_mutex_owned_cancellable};
use super::overlay::StagedTreeOverlay;
use super::pool::ResolvedReadPool;
use super::SyncCoordinator;
use crate::db::Database;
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
    ///   This keeps `drive_locks` completely free during `FullLocal` disk scans, `FullTree`
    ///   reconciliation, pooled metadata transfers, and orphan cleanups.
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
        let friendly_action = if dry_run {
            "全量演练 (Dry-Run)"
        } else if mode == SyncTriggerMode::FullLocal {
            "本地挂载扫描"
        } else if mode_override == Some("TreeRebuildReconcile") {
            "建树并发对账"
        } else {
            "全量目录树同步"
        };
        let (_owned_task_job, task_job_id, task_ctrl) = if let Some((jid, ctrl)) = existing_job {
            (None, jid, ctrl)
        } else {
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
        };

        let mut extra_broadcasts: Vec<PendingBroadcast> = Vec::new();
        let t0 = Instant::now();
        let mode_label = mode_override.unwrap_or(match mode {
            SyncTriggerMode::FullLocal => "full_local",
            _ => "full_tree",
        });
        let mut stats = SyncExecutionStats {
            task_id: task.id.clone(),
            task_name: task.name.clone(),
            mode: mode_label.to_string(),
            dry_run,
            ..Default::default()
        };
        if let Some(notice) = pre_sync_tree_notice {
            stats.sample_actions.push(notice);
        }

        self.update_job_progress(
            &task_job_id,
            "正在扫描目录树并对账 STRM...".to_string(),
            0,
            None,
        );
        let mut was_cancelled = false;
        if !skip_empty_history {
            self.emit_log(
                "INFO",
                "TaskSync",
                format!("任务 '{}' 开始执行「{}」...", task.name, friendly_action),
            );
        }
        let mut scanned_entries_total = 0usize;
        let mut last_progress_report = Instant::now();

        let base_strm_root = PathBuf::from(&task.strm_output_dir);
        let task_strm_roots = Self::collect_task_strm_roots(&task);
        // Acquire `strm_dir_locks` for ALL effective task STRM roots (including absolute
        // `folder_mappings[*].strm_sub_dir` overrides and overlapping parent/child subtrees)
        // BEFORE any `drive_locks` acquisition when `!drive_lock_held` (strict ordering:
        // `strm_dir_locks` -> `drive_locks`), with cooperative `JobControl` cancellation.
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

        let strm_exts = parse_ext_set(&task.strm_exts);
        let meta_exts = parse_ext_set(&task.meta_exts);
        let upload_exts = parse_ext_set(&task.upload_meta_whitelist);
        let exclude_kws = parse_keywords(&task.exclude_keywords);
        let min_bytes = (task.min_video_size_mb as i64) * 1024 * 1024;
        let mappings = task.effective_mappings();

        let mut expected_strm_paths: HashSet<PathBuf> = HashSet::new();
        let mut expected_meta_paths: HashSet<PathBuf> = HashSet::new();
        let mut downstream_events: Vec<DownstreamChangeEvent> = Vec::new();
        // (mapping_strm_root, cloud_monitor_path)
        let mut scanned_roots: Vec<(PathBuf, String)> = Vec::new();

        // Phase 1 (short locked snapshot read): read drive, account, and (for FullTree) subtree snapshots,
        // then immediately release `drive_locks` before scanning disk or transferring metadata.
        let (maybe_drive, maybe_acc, mut preloaded_subtrees) = {
            let snap_lock = if !task.drive_id.is_empty() && !drive_lock_held {
                Some(self.lock_for_drive(&task.drive_id))
            } else {
                None
            };
            let _snap_guard = match snap_lock.as_deref() {
                Some(lock) => Some(lock_mutex_cancellable(lock, Some(&task_ctrl)).await?),
                None => None,
            };
            let did = task.drive_id.clone();
            let is_full_local = mode == SyncTriggerMode::FullLocal;
            let mappings_for_snap = mappings.clone();
            let window_overlay_owned =
                window_overlay.map(|(tok, ov)| (tok.to_string(), ov.clone()));
            self.db
                .run_blocking(move |db| {
                    let maybe_drive = if !did.is_empty() {
                        db.get_drive(&did)?
                    } else {
                        None
                    };
                    let maybe_acc = if let Some(ref d) = maybe_drive {
                        db.get_account(&d.account_id)?
                    } else {
                        None
                    };
                    type SubtreeSnapshot = Option<(String, Vec<(CloudNode, String)>)>;
                    let mut subtrees: Vec<SubtreeSnapshot> =
                        Vec::with_capacity(mappings_for_snap.len());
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
                        let active_overlay =
                            window_overlay_owned.as_ref().and_then(|(exp_tok, ov)| {
                                if drive.start_page_token == *exp_tok {
                                    Some(ov)
                                } else {
                                    None
                                }
                            });
                        for m in &mappings_for_snap {
                            let root_folder_id = if !m.cloud_folder_id.trim().is_empty() {
                                m.cloud_folder_id.trim().to_string()
                            } else if let Some(ov) = active_overlay {
                                ov.find_folder_id_by_path(&db, &drive.drive_id, &m.cloud_path)?
                                    .ok_or_else(|| {
                                        anyhow!(
                                            "在网盘 '{}' 目录树中未找到路径 '{}'",
                                            drive.drive_name,
                                            m.cloud_path
                                        )
                                    })?
                            } else {
                                db.find_folder_id_by_path(&drive.drive_id, &m.cloud_path)?
                                    .ok_or_else(|| {
                                        anyhow!(
                                            "在网盘 '{}' 目录树中未找到路径 '{}'",
                                            drive.drive_name,
                                            m.cloud_path
                                        )
                                    })?
                            };
                            let subtree_items = if let Some(ov) = active_overlay {
                                ov.list_subtree_files_with_rel_path(
                                    &db,
                                    &drive.drive_id,
                                    &root_folder_id,
                                )?
                            } else {
                                db.list_subtree_files_with_rel_path(
                                    &drive.drive_id,
                                    &root_folder_id,
                                )?
                            };
                            subtrees.push(Some((root_folder_id, subtree_items)));
                        }
                    }
                    Ok((maybe_drive, maybe_acc, subtrees))
                })
                .await?
        };
        let drive_name_str = maybe_drive
            .as_ref()
            .map(|d| d.drive_name.as_str())
            .unwrap_or("");
        let mut cached_read_pool: Option<ResolvedReadPool> = None;

        for (m_idx, m) in mappings.iter().enumerate() {
            if task_ctrl.is_cancelled() {
                was_cancelled = true;
                break;
            }
            let m_strm_root = Self::resolve_mapping_strm_root(&base_strm_root, &m.strm_sub_dir);
            if !dry_run {
                let root_to_create = m_strm_root.clone();
                tokio::task::spawn_blocking(move || std::fs::create_dir_all(&root_to_create))
                    .await
                    .map_err(|e| anyhow!("创建输出目录任务异常: {}", e))??;
            }
            if !scanned_roots.iter().any(|(r, _)| r == &m_strm_root) {
                scanned_roots.push((m_strm_root.clone(), m.cloud_path.clone()));
            }

            let mut scoped_task = task.clone();
            scoped_task.local_mount_root =
                Self::resolve_mapping_mount_root(&task, drive_name_str, m);

            if mode == SyncTriggerMode::FullLocal {
                let mount_root_str = scoped_task.local_mount_root.trim().to_string();
                if mount_root_str.is_empty() {
                    bail!(
                        "本地扫描模式要求有效的挂载源目录，当前 '{}' 不存在",
                        scoped_task.local_mount_root
                    );
                }
                let mount_root = PathBuf::from(&mount_root_str);
                self.update_job_progress(
                    &task_job_id,
                    format!("正在扫描本地目录 {}...", mount_root.display()),
                    scanned_entries_total,
                    None,
                );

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

                let coord_bg = self.clone();
                let ctrl_bg = task_ctrl.clone();
                let job_id_bg = task_job_id.clone();
                let task_name_bg = task.name.clone();
                let scoped_task_bg = scoped_task.clone();
                let m_strm_root_bg = m_strm_root.clone();
                let strm_exts_bg = strm_exts.clone();
                let meta_exts_bg = meta_exts.clone();
                let exclude_kws_bg = exclude_kws.clone();
                let mut cur_scanned = scanned_entries_total;
                let mut cur_last_report = last_progress_report;
                let base_strm_created = stats.strm_created;
                let sample_room = 40usize.saturating_sub(stats.sample_actions.len());

                let scan_res =
                    tokio::task::spawn_blocking(move || -> Result<FullLocalScanOutcome> {
                        if !mount_root.exists() {
                            bail!(
                                "本地扫描模式要求有效的挂载源目录，当前 '{}' 不存在",
                                scoped_task_bg.local_mount_root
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

                        for entry in WalkDir::new(&mount_root).into_iter().flatten() {
                            if ctrl_bg.is_cancelled() {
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
                                coord_bg.update_job_progress(
                                    &job_id_bg,
                                    phase_msg.clone(),
                                    cur_scanned,
                                    None,
                                );
                                if !skip_empty_history {
                                    coord_bg.emit_log(
                                        "INFO",
                                        "TaskSync",
                                        format!(
                                            "任务 '{}' 本地扫描进度：{}",
                                            task_name_bg, phase_msg
                                        ),
                                    );
                                }
                            }
                            if !entry.file_type().is_file() {
                                continue;
                            }
                            let full_src = entry.path();
                            let Ok(rel_os) = full_src.strip_prefix(&mount_root) else {
                                continue;
                            };
                            let rel_path = rel_os.to_string_lossy().replace('\\', "/");
                            if is_excluded_by_keywords(&rel_path, &exclude_kws_bg)
                                || (scoped_task_bg.skip_bdmv_fragments
                                    && is_bdmv_or_dvd_fragment(&rel_path))
                            {
                                continue;
                            }
                            let fname = entry.file_name().to_string_lossy();
                            let ext = file_ext_lower(&fname);
                            let fsize = entry.metadata().map(|md| md.len() as i64).unwrap_or(0);

                            if strm_exts_bg.contains(&ext) {
                                if fsize > 0 && fsize < min_bytes {
                                    continue;
                                }
                                let sp = match target_strm_file_path(&m_strm_root_bg, &rel_path) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        tracing::warn!(
                                            rel = %rel_path,
                                            error = %e,
                                            "Skipping unsafe STRM path in local full sync"
                                        );
                                        local_errors.push(format!("{}: {}", rel_path, e));
                                        continue;
                                    }
                                };
                                local_expected_strm_paths.insert(sp.clone());
                                let link = build_strm_content(
                                    &scoped_task_bg,
                                    &full_src.to_string_lossy(),
                                    &rel_path,
                                );
                                match write_strm_if_changed(
                                    &sp,
                                    &link,
                                    scoped_task_bg.force_overwrite_strm,
                                    dry_run,
                                )? {
                                    StrmWriteOutcome::Created => {
                                        local_strm_created += 1;
                                        if local_sample_actions.len() < sample_room {
                                            local_sample_actions
                                                .push(format!("[+STRM] {}", rel_path));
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
                            } else if meta_exts_bg.contains(&ext) {
                                let dst_meta = match Self::join_rel(&m_strm_root_bg, &rel_path) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        tracing::warn!(
                                            rel = %rel_path,
                                            error = %e,
                                            "Skipping unsafe metadata path in local full sync"
                                        );
                                        local_errors.push(format!("{}: {}", rel_path, e));
                                        continue;
                                    }
                                };
                                local_expected_meta_paths.insert(dst_meta.clone());
                                let dst_exists = dst_meta.exists();
                                let same = dst_exists
                                    && dst_meta.metadata().map(|md| md.len() as i64).unwrap_or(-1)
                                        == fsize;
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
                                    &scoped_task_bg,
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
                                    AliveMetaDecision::DownloadFromCloud
                                        | AliveMetaDecision::OverwriteLocalFromCloud
                                ) {
                                    if !dry_run {
                                        if let Some(p) = dst_meta.parent() {
                                            std::fs::create_dir_all(p)?;
                                        }
                                        std::fs::copy(full_src, &dst_meta)?;
                                    }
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
                    })
                    .await
                    .map_err(|e| anyhow!("本地扫描任务异常: {}", e))??;

                was_cancelled = scan_res.was_cancelled;
                scanned_entries_total = scan_res.scanned_entries_total;
                last_progress_report = scan_res.last_progress_report;
                stats.strm_created += scan_res.strm_created;
                stats.strm_updated += scan_res.strm_updated;
                stats.meta_downloaded += scan_res.meta_downloaded;
                stats.sample_actions.extend(scan_res.sample_actions);
                stats.errors.extend(scan_res.errors);
                downstream_events.extend(scan_res.downstream_events);
                expected_strm_paths.extend(scan_res.expected_strm_paths);
                expected_meta_paths.extend(scan_res.expected_meta_paths);
            } else {
                let drive = maybe_drive
                    .as_ref()
                    .ok_or_else(|| anyhow!("该任务未绑定 Google 网盘"))?;
                let acc = maybe_acc
                    .as_ref()
                    .ok_or_else(|| anyhow!("该网盘绑定的 Google 账号不存在"))?;

                let (root_folder_id, subtree_items) = preloaded_subtrees
                    .get_mut(m_idx)
                    .and_then(|slot| slot.take())
                    .ok_or_else(|| anyhow!("目录树快照缺失"))?;
                let monitor_prefix =
                    Self::normalize_monitor_prefix(&drive.drive_name, &m.cloud_path);
                let subtree_total = subtree_items.len();
                self.update_job_progress(
                    &task_job_id,
                    format!("正在对账 {} 个目录树节点...", subtree_total),
                    0,
                    Some(subtree_total),
                );

                // Pre-index duplicate sibling directories and duplicate sibling files inside this subtree
                let mut parent_of: HashMap<String, String> = HashMap::with_capacity(subtree_total);
                let mut dir_groups: HashMap<(String, String), Vec<(String, String)>> =
                    HashMap::new();
                let mut file_groups: HashMap<(String, String), Vec<(String, String)>> =
                    HashMap::new();
                for (n, rp) in &subtree_items {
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

                let coord_bg = self.clone();
                let ctrl_bg = task_ctrl.clone();
                let job_id_bg = task_job_id.clone();
                let scoped_task_bg = scoped_task.clone();
                let m_strm_root_bg = m_strm_root.clone();
                let strm_exts_bg = strm_exts.clone();
                let meta_exts_bg = meta_exts.clone();
                let upload_exts_bg = upload_exts.clone();
                let exclude_kws_bg = exclude_kws.clone();
                let base_strm_created = stats.strm_created;
                let sample_room = 40usize.saturating_sub(stats.sample_actions.len());
                let conflict_room = 200usize.saturating_sub(stats.duplicate_conflicts.len());
                let mut exp_strms_bg = std::mem::take(&mut expected_strm_paths);
                let mut exp_metas_bg = std::mem::take(&mut expected_meta_paths);

                let reconcile =
                    tokio::task::spawn_blocking(move || -> Result<FullTreeReconcileOutcome> {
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
                            if ctrl_bg.is_cancelled() {
                                local_cancelled = true;
                                break;
                            }
                            if (idx + 1) % 300 == 0 {
                                coord_bg.update_job_progress(
                                    &job_id_bg,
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
                            if node.is_dir {
                                continue;
                            }
                            if is_excluded_by_keywords(&rel_path, &exclude_kws_bg)
                                || (scoped_task_bg.skip_bdmv_fragments
                                    && is_bdmv_or_dvd_fragment(&rel_path))
                            {
                                continue;
                            }
                            let full_cp =
                                format!("{}/{}", monitor_prefix.trim_end_matches('/'), rel_path);
                            let ext = file_ext_lower(&node.name);
                            if strm_exts_bg.contains(&ext) {
                                if node.size > 0 && node.size < min_bytes {
                                    continue;
                                }
                                let sp = match target_strm_file_path(&m_strm_root_bg, &rel_path) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        tracing::warn!(
                                            rel = %rel_path,
                                            error = %e,
                                            "Skipping unsafe STRM path in cloud full sync"
                                        );
                                        local_errors.push(format!("{}: {}", rel_path, e));
                                        continue;
                                    }
                                };
                                let is_first_for_sp = exp_strms_bg.insert(sp.clone());
                                if !is_first_for_sp {
                                    continue;
                                }

                                // Detect duplicate ancestor folder or duplicate sibling file
                                let mut dup_reason: Option<(&'static str, String, usize)> = None;
                                let mut cur_parent = node.parent_id.as_str();
                                let mut hop_guard = 0usize;
                                while !cur_parent.is_empty()
                                    && cur_parent != root_folder_id
                                    && hop_guard < 64
                                {
                                    hop_guard += 1;
                                    if let Some((dir_rel, cnt)) = dup_dir_by_id.get(cur_parent) {
                                        // Keep walking up so outermost duplicate folder is reported
                                        dup_reason = Some(("duplicate_dir", dir_rel.clone(), *cnt));
                                    }
                                    match parent_of.get(cur_parent) {
                                        Some(next_p) => cur_parent = next_p.as_str(),
                                        None => break,
                                    }
                                }
                                if dup_reason.is_none() {
                                    if let Some((file_rel, cnt)) = dup_file_by_id.get(&node.id) {
                                        dup_reason =
                                            Some(("duplicate_file", file_rel.clone(), *cnt));
                                    }
                                }

                                if let Some((kind, target, count)) = dup_reason {
                                    if !sp.exists() {
                                        let skipped = duplicate_policy == DuplicateStrmPolicy::Skip;
                                        if local_dup_conflicts.len() < conflict_room {
                                            local_dup_conflicts.push(DuplicateStrmConflict {
                                                rel_path: rel_path.clone(),
                                                conflict_kind: kind.to_string(),
                                                conflict_target: target,
                                                duplicate_count: count,
                                                skipped,
                                            });
                                        }
                                        if skipped {
                                            local_dup_skipped += 1;
                                            if local_sample_actions.len() < sample_room {
                                                local_sample_actions
                                                    .push(format!("[跳过重名冲突] {}", rel_path));
                                            }
                                            continue;
                                        }
                                    }
                                }

                                let link = build_strm_content(&scoped_task_bg, &full_cp, &rel_path);
                                match write_strm_if_changed(
                                    &sp,
                                    &link,
                                    scoped_task_bg.force_overwrite_strm,
                                    dry_run,
                                )? {
                                    StrmWriteOutcome::Created => {
                                        local_strm_created += 1;
                                        if local_sample_actions.len() < sample_room {
                                            local_sample_actions
                                                .push(format!("[+STRM] {}", rel_path));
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
                            } else if meta_exts_bg.contains(&ext) {
                                let dst_meta = match Self::join_rel(&m_strm_root_bg, &rel_path) {
                                    Ok(p) => p,
                                    Err(e) => {
                                        tracing::warn!(
                                            rel = %rel_path,
                                            error = %e,
                                            "Skipping unsafe metadata path in cloud full sync"
                                        );
                                        local_errors.push(format!("{}: {}", rel_path, e));
                                        continue;
                                    }
                                };
                                let is_first_for_meta = exp_metas_bg.insert(dst_meta.clone());
                                if !is_first_for_meta {
                                    continue;
                                }

                                let local_exists = dst_meta.exists();
                                let same_content = if local_exists {
                                    if !node.md5_checksum.is_empty() {
                                        compute_file_md5(&dst_meta)
                                            .map(|m| m.eq_ignore_ascii_case(&node.md5_checksum))
                                            .unwrap_or(false)
                                    } else {
                                        dst_meta.metadata().map(|md| md.len() as i64).unwrap_or(-1)
                                            == node.size
                                    }
                                } else {
                                    false
                                };
                                let local_mtime = dst_meta
                                    .metadata()
                                    .and_then(|md| md.modified())
                                    .ok()
                                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                                    .map(|d| d.as_secs() as i64)
                                    .unwrap_or(0);
                                let can_upload = upload_exts_bg.contains(&ext)
                                    && !is_stream_tech_cache(&node.name);
                                let dec = evaluate_alive_metadata(
                                    &scoped_task_bg,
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
                                    AliveMetaDecision::DownloadFromCloud
                                    | AliveMetaDecision::OverwriteLocalFromCloud => {
                                        if dry_run {
                                            local_meta_downloaded += 1;
                                            if local_sample_actions.len() < sample_room {
                                                local_sample_actions
                                                    .push(format!("[+元数据] {}", rel_path));
                                            }
                                        } else {
                                            let use_local_mount = scoped_task_bg
                                                .meta_download_source
                                                == MetaDownloadSource::LocalMount
                                                && !scoped_task_bg
                                                    .local_mount_root
                                                    .trim()
                                                    .is_empty();
                                            pending_meta_dls.push(PendingMetaDl {
                                                node,
                                                full_cp,
                                                rel_path,
                                                dst: dst_meta,
                                                local_mount_root: scoped_task_bg
                                                    .local_mount_root
                                                    .clone(),
                                                use_local_mount,
                                                is_overwrite: dec
                                                    == AliveMetaDecision::OverwriteLocalFromCloud,
                                            });
                                        }
                                    }
                                    AliveMetaDecision::UploadOverwriteToCloud => {
                                        if dry_run {
                                            local_meta_uploaded += 1;
                                        } else {
                                            pending_meta_ups.push(MetaUploadItem {
                                                drive_id: node.drive_id.clone(),
                                                parent_id: node.parent_id.clone(),
                                                existing_file_id: Some(node.id.clone()),
                                                file_name: node.name.clone(),
                                                rel_path: rel_path.clone(),
                                                src: dst_meta,
                                            });
                                        }
                                    }
                                    _ => {}
                                }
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
                            expected_strm_paths: exp_strms_bg,
                            expected_meta_paths: exp_metas_bg,
                            pending_meta_dls,
                            pending_meta_ups,
                        })
                    })
                    .await
                    .map_err(|e| anyhow!("目录树对账任务异常: {}", e))??;

                was_cancelled = reconcile.was_cancelled;
                stats.strm_created += reconcile.strm_created;
                stats.strm_updated += reconcile.strm_updated;
                stats.meta_downloaded += reconcile.meta_downloaded;
                stats.meta_uploaded += reconcile.meta_uploaded;
                stats.duplicate_conflicts_skipped += reconcile.duplicate_conflicts_skipped;
                stats
                    .duplicate_conflicts
                    .extend(reconcile.duplicate_conflicts);
                stats.sample_actions.extend(reconcile.sample_actions);
                stats.errors.extend(reconcile.errors);
                downstream_events.extend(reconcile.downstream_events);
                expected_strm_paths = reconcile.expected_strm_paths;
                expected_meta_paths = reconcile.expected_meta_paths;
                let pending_meta_dls = reconcile.pending_meta_dls;
                let pending_meta_ups = reconcile.pending_meta_ups;

                // Concurrent SA-pooled metadata downloads for this mapping (auto-adaptive + 429 dynamic backoff)
                if !was_cancelled && !pending_meta_dls.is_empty() {
                    if cached_read_pool.is_none() {
                        cached_read_pool =
                            Some(self.resolve_drive_read_pool_cached(drive, acc).await);
                    }
                    let read_pool = cached_read_pool.as_ref().expect("cached read pool");
                    let dl_outcome = self
                        .run_concurrent_meta_downloads(
                            pending_meta_dls,
                            &drive.drive_id,
                            read_pool,
                            scoped_task.num_threads,
                            scoped_task.meta_download_cap,
                            Some(&task_job_id),
                            Some(&task_ctrl),
                        )
                        .await;
                    was_cancelled = dl_outcome.was_cancelled;
                    stats.meta_downloaded += dl_outcome.downloaded;
                    stats.errors.extend(dl_outcome.errors);
                    downstream_events.extend(dl_outcome.events.into_iter().flatten());
                }

                // Gentle concurrent metadata overwrite uploads using writable accounts
                if !was_cancelled && !pending_meta_ups.is_empty() {
                    let (w_accts, w_pkey, w_strat, w_cd) =
                        self.resolve_drive_write_pool(drive, acc, None, false).await;
                    if w_accts.is_empty() {
                        stats.errors.push(
                            "元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）"
                                .to_string(),
                        );
                    } else {
                        let up_conc = Self::resolve_meta_upload_streams(
                            scoped_task.meta_upload_streams,
                            w_accts.len(),
                            scoped_task.meta_upload_cap,
                            pending_meta_ups.len(),
                        );
                        let write_pool = MetaWritePool {
                            accounts: Arc::new(w_accts),
                            pool_key: w_pkey,
                            strategy: w_strat,
                            cooldown_base_secs: w_cd,
                        };
                        let pipeline =
                            MetadataTransferPipeline::new(self.gdrive.clone(), self.db.clone());
                        let up_outcome = pipeline
                            .upload_batch(
                                pending_meta_ups,
                                &write_pool,
                                MetaUploadOptions {
                                    concurrency: up_conc,
                                    use_resumable: false,
                                    upsert_node_immediately: false,
                                    control: Some(task_ctrl.clone()),
                                },
                            )
                            .await;
                        if up_outcome.was_cancelled {
                            was_cancelled = true;
                        }
                        let mut uploaded_nodes =
                            Vec::with_capacity(up_outcome.uploaded_items.len());
                        for (_rel, up_node) in up_outcome.uploaded_items {
                            stats.meta_uploaded += 1;
                            uploaded_nodes.push(up_node);
                        }
                        for (_rel, err) in up_outcome.errors {
                            stats.errors.push(err);
                        }
                        if !uploaded_nodes.is_empty() {
                            let _commit_guard = if !task.drive_id.is_empty() && !drive_lock_held {
                                let lock = self.lock_for_drive(&task.drive_id);
                                Some(lock_mutex_owned_cancellable(lock, Some(&task_ctrl)).await?)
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
                    }
                }
            }
        }

        // Orphan STRM & local-only metadata scan ONLY inside mapped target roots.
        // CRITICAL: Never run orphan cleanup if the user cancelled midway, otherwise un-scanned
        // existing STRMs would be falsely treated as orphans and deleted!
        let mut stale_strms: Vec<(PathBuf, PathBuf)> = Vec::new();
        let mut local_only_metas: Vec<(PathBuf, String, String, String)> = Vec::new();

        if was_cancelled {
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
        } else {
            let roots_bg = scanned_roots.clone();
            let exp_strms_bg = expected_strm_paths.clone();
            let exp_metas_bg = expected_meta_paths.clone();
            let meta_exts_bg = meta_exts.clone();
            let ctrl_bg = task_ctrl.clone();
            let (found_stale, found_local_metas, orphan_cancelled) =
                tokio::task::spawn_blocking(move || {
                    let mut stale: Vec<(PathBuf, PathBuf)> = Vec::new();
                    let mut local_metas: Vec<(PathBuf, String, String, String)> = Vec::new();
                    let mut cancelled = false;
                    for (m_strm_root, m_cloud_path) in &roots_bg {
                        if ctrl_bg.is_cancelled() {
                            cancelled = true;
                            break;
                        }
                        if !m_strm_root.exists() {
                            continue;
                        }
                        for entry in WalkDir::new(m_strm_root).into_iter().flatten() {
                            if ctrl_bg.is_cancelled() {
                                cancelled = true;
                                break;
                            }
                            if !entry.file_type().is_file() {
                                continue;
                            }
                            let p = entry.path().to_path_buf();
                            let fname = entry.file_name().to_string_lossy();
                            let ext = file_ext_lower(&fname);
                            if ext == ".strm" {
                                if !exp_strms_bg.contains(&p) {
                                    stale.push((p, m_strm_root.clone()));
                                }
                            } else if meta_exts_bg.contains(&ext) && !exp_metas_bg.contains(&p) {
                                if let Ok(rel_os) = p.strip_prefix(m_strm_root) {
                                    let rel_s = rel_os.to_string_lossy().replace('\\', "/");
                                    local_metas.push((p, rel_s, ext, m_cloud_path.clone()));
                                }
                            }
                        }
                        if cancelled {
                            break;
                        }
                    }
                    (stale, local_metas, cancelled)
                })
                .await
                .map_err(|e| anyhow!("孤儿扫描任务异常: {}", e))?;

            if orphan_cancelled {
                was_cancelled = true;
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
            } else {
                stale_strms = found_stale;
                local_only_metas = found_local_metas;
            }
        }

        let total_existing = expected_strm_paths.len() + stale_strms.len();
        if let Some(reason) = if dry_run || was_cancelled {
            None
        } else {
            Self::should_trigger_circuit_breaker(
                task.circuit_breaker_enabled,
                task.max_delete_count,
                task.max_delete_ratio,
                stale_strms.len(),
                stats.strm_created,
                total_existing,
            )
        } {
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
                let _guard = lock_mutex_cancellable(&lock, Some(&task_ctrl)).await?;
                self.db.save_pending_approval(&batch).await?;
            } else {
                self.db.save_pending_approval(&batch).await?;
            }
            stats.circuit_breaker_triggered = true;
            stats.pending_approval_id = Some(batch.id);
            self.emit_log("WARN", "DeleteGuard", &batch.reason);
            extra_broadcasts.push(PendingBroadcast {
                event_kind: "circuit_breaker".into(),
                title: "StrmFlow 全量同步删除阈值告警".into(),
                body: batch.reason.clone(),
            });
        } else if !stale_strms.is_empty() {
            let stale_bg = stale_strms;
            let enable_gc = task.enable_paired_orphan_gc;
            let protect_subs = task.protect_subtitles_on_delete;
            let clean_empty = task.clean_empty_folders;
            let sample_room = 40usize.saturating_sub(stats.sample_actions.len());
            let (deleted_cnt, gc_cnt, sample_actions, del_events) =
                tokio::task::spawn_blocking(move || {
                    let mut del_cnt = 0usize;
                    let mut gc_total = 0usize;
                    let mut samples: Vec<String> = Vec::new();
                    let mut events: Vec<DownstreamChangeEvent> = Vec::with_capacity(stale_bg.len());
                    let mut gc_batches_by_root: BTreeMap<PathBuf, Vec<PathBuf>> = BTreeMap::new();
                    for (sp, m_strm_root) in &stale_bg {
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
            stats.strm_deleted += deleted_cnt;
            stats.meta_deleted_or_gc += gc_cnt;
            stats.sample_actions.extend(sample_actions);
            downstream_events.extend(del_events);
        }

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
            let can_upload = upload_exts.contains(&ext) && !is_stream_tech_cache(&rel_s);
            let dec = evaluate_alive_metadata(
                &task,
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
                    if let (Some(ref drive), Some(_)) = (&maybe_drive, &maybe_acc) {
                        let parent_rel = Path::new(&rel_s)
                            .parent()
                            .map(|p| p.to_string_lossy().replace('\\', "/"))
                            .unwrap_or_default();
                        let full_parent_cp = if parent_rel.is_empty() {
                            m_cloud_path.clone()
                        } else {
                            format!("{}/{}", m_cloud_path.trim_end_matches('/'), parent_rel)
                        };
                        if let Ok(Some(parent_fid)) = self
                            .db
                            .find_folder_id_by_path(&drive.drive_id, &full_parent_cp)
                            .await
                        {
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
                    }
                }
                _ => {}
            }
        }

        if !local_metas_to_delete.is_empty() {
            let sample_room = 40usize.saturating_sub(stats.sample_actions.len());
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
            stats.meta_deleted_or_gc += deleted_cnt;
            stats.sample_actions.extend(samples);
        }

        if !was_cancelled && !pending_local_uploads.is_empty() {
            if let (Some(ref drive), Some(ref acc)) = (&maybe_drive, &maybe_acc) {
                let (w_accts, w_pkey, w_strat, w_cd) =
                    self.resolve_drive_write_pool(drive, acc, None, false).await;
                if w_accts.is_empty() {
                    stats.errors.push(
                        "本地新增元数据回传跳过：当前网盘没有可用的可写账号（均开启只读锁或仅为查看者）"
                            .to_string(),
                    );
                } else {
                    let up_conc = Self::resolve_meta_upload_streams(
                        task.meta_upload_streams,
                        w_accts.len(),
                        task.meta_upload_cap,
                        pending_local_uploads.len(),
                    );
                    let write_pool = MetaWritePool {
                        accounts: Arc::new(w_accts),
                        pool_key: w_pkey,
                        strategy: w_strat,
                        cooldown_base_secs: w_cd,
                    };
                    let pipeline =
                        MetadataTransferPipeline::new(self.gdrive.clone(), self.db.clone());
                    let up_outcome = pipeline
                        .upload_batch(
                            pending_local_uploads,
                            &write_pool,
                            MetaUploadOptions {
                                concurrency: up_conc,
                                use_resumable: false,
                                upsert_node_immediately: false,
                                control: Some(task_ctrl.clone()),
                            },
                        )
                        .await;
                    let mut uploaded_nodes = Vec::with_capacity(up_outcome.uploaded_items.len());
                    for (rel_s, uploaded_node) in up_outcome.uploaded_items {
                        stats.meta_uploaded += 1;
                        if stats.sample_actions.len() < 40 {
                            stats.sample_actions.push(format!("[上传元数据] {}", rel_s));
                        }
                        uploaded_nodes.push(uploaded_node);
                    }
                    for (_rel_s, err) in up_outcome.errors {
                        stats.errors.push(err);
                    }
                    if !uploaded_nodes.is_empty() {
                        let _commit_guard = if !task.drive_id.is_empty() && !drive_lock_held {
                            let lock = self.lock_for_drive(&task.drive_id);
                            Some(lock_mutex_owned_cancellable(lock, Some(&task_ctrl)).await?)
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
                }
            }
        }

        stats.duration_ms = t0.elapsed().as_millis();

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

        if !dry_run {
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
                            tokio::time::timeout(
                                std::time::Duration::from_millis(250),
                                lock.lock_owned(),
                            )
                            .await
                            .ok()
                        } else {
                            Some(lock_mutex_owned_cancellable(lock, Some(&task_ctrl)).await?)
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
                crate::metrics::record_sync_run(
                    sync_mode,
                    outcome,
                    stats.duration_ms as f64 / 1000.0,
                );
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
                self.emit_internal_event(
                    "task_completed",
                    if task.drive_id.is_empty() {
                        None
                    } else {
                        Some(task.drive_id.clone())
                    },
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
                        if task.drive_id.is_empty() {
                            None
                        } else {
                            Some(task.drive_id.clone())
                        },
                        Some(task.id.clone()),
                        serde_json::json!({
                            "task_id": task.id,
                            "task_name": task.name,
                        }),
                    );
                }
            }

            let pending_downstream =
                if !downstream_events.is_empty() || !extra_broadcasts.is_empty() {
                    let protected_roots: Vec<String> = scanned_roots
                        .iter()
                        .flat_map(|(r, cp)| {
                            [norm_slash_path(&r.to_string_lossy()), norm_slash_path(cp)]
                        })
                        .collect();
                    if !downstream_events.is_empty() {
                        self.record_downstream_media_activities(
                            &task,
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
                } else {
                    None
                };
            return Ok((stats, pending_downstream));
        }

        Ok((stats, None))
    }
}
