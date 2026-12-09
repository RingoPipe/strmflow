use super::helpers::{is_pure_attribute_touch, should_use_sync_rclone_barrier};
use super::locks::lock_mutex_cancellable;
use super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange, StagedTreeOverlay};
use super::pool::ResolvedReadPool;
use super::SyncCoordinator;
use crate::db::BlockingReadDb;
use crate::gdrive::DriveChangeEntry;
use crate::integrations::{IntegrationDispatcher, RcloneRefreshHint};
use crate::job_control::JobControl;
use crate::models::*;
use crate::path_utils::is_strict_descendant_path;
use anyhow::{anyhow, bail, Result};
use chrono::Utc;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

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
    pub(super) summary_title: String,
    pub(super) broadcast_event: String,
    pub(super) broadcast_title: String,
    pub(super) stats: SyncExecutionStats,
    pub(super) extra_broadcasts: Vec<PendingBroadcast>,
}

impl SyncCoordinator {
    pub(super) fn build_incremental_apply_snapshot(
        db: &BlockingReadDb,
        drive_id: &str,
        changes: &[ResolvedCloudChange],
        overlay: &StagedTreeOverlay,
    ) -> IncrementalApplySnapshot {
        let mut snapshot = IncrementalApplySnapshot::default();
        for ch in changes {
            if ch.is_dir
                && ch.new_path.is_some()
                && !snapshot.dir_subtrees.contains_key(&ch.file_id)
            {
                if let Ok(descendants) =
                    overlay.list_subtree_files_with_rel_path(db, drive_id, &ch.file_id)
                {
                    snapshot
                        .dir_subtrees
                        .insert(ch.file_id.clone(), descendants);
                }
            }
            if !ch.old_parent_id.is_empty()
                && !ch.old_name.is_empty()
                && (ch.new_path.is_none() || ch.old_path != ch.new_path)
            {
                let key = (
                    ch.old_parent_id.clone(),
                    ch.old_name.clone(),
                    ch.file_id.clone(),
                );
                snapshot.surviving_siblings.entry(key).or_insert_with(|| {
                    overlay
                        .find_surviving_sibling(
                            db,
                            drive_id,
                            &ch.old_parent_id,
                            &ch.old_name,
                            &ch.file_id,
                        )
                        .unwrap_or(false)
                });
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
                let summary = IntegrationDispatcher::format_tree_summary(
                    &item.summary_title,
                    &item.stats,
                    &item.downstream_events,
                );
                let proxy_client = self.gdrive.get_client();
                let (emby_logs, webhook_logs, _notify_logs) = tokio::join!(
                    self.dispatcher.notify_emby_changes(
                        &item.cfg.emby_servers,
                        &item.downstream_events,
                        &item.protected_roots,
                    ),
                    self.dispatcher.notify_outbound_webhooks(
                        &item.cfg.outbound_webhooks,
                        &item.task_name,
                        &item.drive_id,
                        &item.downstream_events,
                        &item.protected_roots,
                    ),
                    self.dispatcher.broadcast_notification(
                        &item.cfg,
                        &proxy_client,
                        &item.broadcast_event,
                        &item.broadcast_title,
                        &summary,
                    ),
                );
                for m in emby_logs {
                    self.emit_log("INFO", "Emby", m);
                }
                for m in webhook_logs {
                    self.emit_log("INFO", "Webhook", m);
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
        if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
            bail!("任务已取消");
        }
        let drive_id_owned = drive_id.to_string();
        let (initial_drive, tasks) = self
            .db
            .run_blocking(move |db| {
                let initial_drive = db
                    .get_drive(&drive_id_owned)?
                    .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                let tasks: Vec<SyncTask> = db
                    .list_tasks()?
                    .into_iter()
                    .filter(|t| t.enabled && t.drive_id == drive_id_owned)
                    .collect();
                Ok((initial_drive, tasks))
            })
            .await?;
        let cfg = self.db.load_config()?;

        // Pre-flight mount health check OUTSIDE `drive_locks` BEFORE mutating SQLite or advancing start_page_token
        if !dry_run {
            let mut mount_err_reports = Vec::new();
            for task in &tasks {
                if let Err(e) = self.ensure_task_mount_healthy(task, &cfg).await {
                    let mut err_rep = SyncExecutionStats {
                        task_id: task.id.clone(),
                        task_name: task.name.clone(),
                        mode: trigger_source.to_string(),
                        dry_run,
                        ..Default::default()
                    };
                    err_rep.errors.push(e.to_string());
                    mount_err_reports.push(err_rep);
                }
            }
            if !mount_err_reports.is_empty() {
                self.emit_log(
                    "WARN",
                    "MountGuard",
                    format!(
                        "网盘 '{}' 存在掉盘拦截任务，本次暂不推进游标，待挂载恢复后自动重放",
                        initial_drive.drive_name
                    ),
                );
                return Ok(mount_err_reports);
            }
        }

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
        if let Some(ref jid) = inc_job_id {
            self.update_job_progress(jid, "正在拉取云端增量变更...".to_string(), 0, None);
        }

        // Serialize overlapping incremental runs on the same drive so dropping `drive_locks`
        // across an Rclone barrier wait never causes a thundering herd of duplicate `[T0 -> T1]`
        // fetches/refreshes, while still keeping `drive_locks` free for other drive operations.
        let inc_lock = self.incremental_lock_for_drive(drive_id);
        let mut inc_guard = Some(lock_mutex_cancellable(&inc_lock, parent_ctrl).await?);
        let lock = self.lock_for_drive(drive_id);

        const MAX_CAS_ATTEMPTS: usize = 3;
        for _attempt in 0..MAX_CAS_ATTEMPTS {
            // Short locked snapshot read: read drive & account credentials, then immediately drop `drive_locks`
            // before paginating Google Drive changes.
            let (drive, acc, watch_acc) = {
                let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let drive_id_owned = drive_id.to_string();
                self.db
                    .run_blocking(move |db| {
                        let drive = db
                            .get_drive(&drive_id_owned)?
                            .ok_or_else(|| anyhow!("Drive '{}' not found", drive_id_owned))?;
                        let acc = db.get_account(&drive.account_id)?.ok_or_else(|| {
                            anyhow!("Google account '{}' not found", drive.account_id)
                        })?;
                        let watch_acc = if drive.effective_watch_account_id() != drive.account_id {
                            db.get_account(drive.effective_watch_account_id())?
                                .unwrap_or_else(|| acc.clone())
                        } else {
                            acc.clone()
                        };
                        Ok((drive, acc, watch_acc))
                    })
                    .await?
            };
            let base_token = drive.start_page_token.clone();

            // Guard against massive single-threaded `changes.list` backlogs (e.g. >20,000 changes after bulk dedupe/move)
            let max_inc_pages = if !dry_run && drive.is_team_drive {
                Some(20usize)
            } else {
                None
            };
            // Fetch incremental changes OUTSIDE `drive_locks` while `drive_incremental_locks` serializes overlapping runs.
            let fetch_res = self
                .gdrive
                .fetch_incremental_changes_with_progress(
                    &watch_acc,
                    &drive.drive_id,
                    drive.is_team_drive,
                    &base_token,
                    max_inc_pages,
                    |pages, cnt| {
                        if let Some(ref jid) = inc_job_id {
                            self.update_job_progress(
                                jid,
                                format!("正在拉取云端增量变更：第 {} 页（累计 {} 条）...", pages, cnt),
                                cnt,
                                None,
                            );
                        } else if pages == 3 || pages % 5 == 0 {
                            self.emit_log(
                                "INFO",
                                trigger_source,
                                format!(
                                    "网盘 '{}' 正在追平大量云端变更：已拉取第 {} 页（累计 {} 条）...",
                                    drive.drive_name, pages, cnt
                                ),
                            );
                        }
                    },
                )
                .await;

            let (new_token, raw_changes) = match fetch_res {
                Ok(pair) => pair,
                Err(e) if e.to_string().contains("INCREMENTAL_BACKLOG_OVERFLOW") => {
                    crate::metrics::record_sync_incremental_overflow();
                    if trigger_source == "PreTreeSyncCatchup" {
                        return Err(e);
                    }
                    self.emit_log(
                        "WARN",
                        trigger_source,
                        format!(
                            "网盘 '{}' 待追平云端变更超过 20,000 条（{}），自动切换为多流并发重建目录树以快速推进游标...",
                            drive.drive_name, e
                        ),
                    );
                    if let Some(ref jid) = inc_job_id {
                        self.update_job_progress(
                            jid,
                            "待追平变更超 2 万条，切换为多流并发重建目录树...".to_string(),
                            0,
                            None,
                        );
                    }
                    // Release `drive_incremental_locks` BEFORE two-phase lockless full-tree pull
                    // (preserves lock ordering with `drive_maintenance_locks`)!
                    drop(inc_guard.take());
                    let _ = self
                        .pull_drive_full_tree_two_phase_with_control(
                            drive_id,
                            inc_job_id.as_deref(),
                            false,
                            false,
                            false,
                            parent_ctrl,
                        )
                        .await?
                        .ok_or_else(|| anyhow!("全量拉取目录树已手动停止"))?;
                    let mut reconciled = Vec::new();
                    for t in &tasks {
                        if parent_ctrl.map(|c| c.is_cancelled()).unwrap_or(false) {
                            bail!("任务已取消");
                        }
                        if let Some(ref jid) = inc_job_id {
                            self.update_job_progress(
                                jid,
                                format!("目录树重建完成，正在对账任务「{}」...", t.name),
                                0,
                                None,
                            );
                        }
                        let task_existing_job = inc_job_id
                            .as_ref()
                            .and_then(|jid| self.get_job_control(jid).map(|c| (jid.clone(), c)));
                        match Box::pin(self.run_task_full_sync_core(
                            &t.id,
                            SyncTriggerMode::FullTree,
                            false,
                            false,
                            DuplicateStrmPolicy::Skip,
                            Some("TreeRebuildReconcile"),
                            true,
                            task_existing_job,
                        ))
                        .await
                        {
                            Ok(st) => reconciled.push(st),
                            Err(err) => {
                                self.emit_log(
                                    "WARN",
                                    trigger_source,
                                    format!(
                                        "网盘 '{}' 溢出重建后对账任务 '{}' 失败: {}",
                                        drive.drive_name, t.name, err
                                    ),
                                );
                            }
                        }
                    }
                    return Ok(reconciled);
                }
                Err(e) => return Err(e),
            };

            if raw_changes.is_empty() {
                if !dry_run && new_token != base_token {
                    let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                    let cur_token = self
                        .db
                        .get_drive(drive_id)
                        .await?
                        .map(|d| d.start_page_token)
                        .unwrap_or_default();
                    if cur_token != base_token {
                        continue;
                    }
                    self.db
                        .refresh_drive_stats_and_token(drive_id, &new_token)
                        .await?;
                }
                self.emit_log(
                    "INFO",
                    trigger_source,
                    format!(
                        "网盘 '{}' 无新增变更 (Token={})",
                        drive.drive_name, new_token
                    ),
                );
                return Ok(Vec::new());
            }

            let raw_len = raw_changes.len();
            // Pass 1: Filter self-uploads + coalesce + snapshot old_node/old_path under a short `drive_locks` read
            struct StagedChange {
                entry: DriveChangeEntry,
                is_dir: bool,
                old_path: Option<String>,
                old_parent_id: String,
                old_name: String,
                old_md5: String,
                old_size: i64,
            }
            let (coalesced_len, mut staged_alive, mut staged_deleted, cas_ok_pass1) = {
                let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let drive_id_owned = drive_id.to_string();
                let base_token_owned = base_token.clone();
                self.db
                    .run_blocking(move |db| {
                        let cur_token = db
                            .get_drive(&drive_id_owned)?
                            .map(|d| d.start_page_token)
                            .unwrap_or_default();
                        if cur_token != base_token_owned {
                            return Ok((0usize, Vec::new(), Vec::new(), false));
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
                                if let Some(ref n) = ch.node {
                                    !BlockingReadDb::is_self_upload_match(
                                        &self_uploads,
                                        &n.id,
                                        &n.md5_checksum,
                                    )
                                } else {
                                    true
                                }
                            })
                            .collect();
                        let coalesced = Self::coalesce_raw_changes(filtered_raw);
                        let coalesced_len = coalesced.len();
                        let coalesced_ids: Vec<&str> =
                            coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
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
                        Ok((coalesced_len, staged_alive, staged_deleted, true))
                    })
                    .await?
            };
            if !cas_ok_pass1 {
                continue;
            }
            if let Some(ref jid) = inc_job_id {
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
                    drive.drive_name, raw_len, coalesced_len
                ),
            );

            // Pass 2: Stage all alive nodes in memory overlay (ZERO SQLite writes before tasks finish)
            staged_alive.sort_by_key(|sc| !sc.is_dir);
            let mut overlay = StagedTreeOverlay::default();
            for sc in &staged_alive {
                if let Some(ref node) = sc.entry.node {
                    overlay.upsert(node.clone());
                }
            }

            // Active ancestor backfill OUTSIDE `drive_locks` for orphan nodes whose parent directory is missing from local tree.
            // Batch initial path resolution into a single run_blocking call to avoid N+1 spawn_blocking loops.
            const MAX_BACKFILL_CALLS_PER_BATCH: usize = 64;
            const MAX_BACKFILL_HOPS_PER_NODE: usize = 32;
            let mut backfill_calls = 0usize;
            let mut backfilled_ancestors = 0usize;
            let mut failed_parent_ids: HashSet<String> = HashSet::new();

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
                let Some(ref node) = sc.entry.node else {
                    continue;
                };
                if initial_paths.get(idx).and_then(|p| p.as_ref()).is_some() {
                    continue;
                }
                let mut cur_pid = node.parent_id.clone();
                let mut hops = 0usize;
                while !cur_pid.is_empty()
                    && cur_pid != drive.drive_id
                    && hops < MAX_BACKFILL_HOPS_PER_NODE
                    && backfill_calls < MAX_BACKFILL_CALLS_PER_BATCH
                {
                    let drive_id_q = drive.drive_id.clone();
                    let cur_pid_q = cur_pid.clone();
                    let failed_q = failed_parent_ids.clone();
                    let remaining_hops = MAX_BACKFILL_HOPS_PER_NODE - hops;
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
                        break;
                    };
                    backfill_calls += 1;
                    match self
                        .gdrive
                        .fetch_file_node_by_id(
                            &watch_acc,
                            &drive.drive_id,
                            drive.is_team_drive,
                            &fetch_pid,
                        )
                        .await
                    {
                        Ok(Some(parent_node)) => {
                            let next_pid = parent_node.parent_id.clone();
                            overlay.upsert_backfilled_ancestor(parent_node);
                            backfilled_ancestors += 1;
                            cur_pid = next_pid;
                            hops += 1;
                        }
                        Ok(None) | Err(_) => {
                            failed_parent_ids.insert(fetch_pid);
                            break;
                        }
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

            // Pass 2b & Pass 3: Resolve new paths and stage deletes parent-first under a short `drive_locks` read
            staged_deleted.sort_by(|a, b| {
                let la = a.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
                let lb = b.old_path.as_deref().map(|s| s.len()).unwrap_or(usize::MAX);
                la.cmp(&lb)
            });
            let (resolved_changes, orphan_alive_count, cas_ok_pass3) = {
                let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let mut deleted_dir_ancestors: Vec<String> = Vec::new();
                let mut kept_deleted = Vec::with_capacity(staged_deleted.len());
                let mut deleted_dir_ids_to_count: Vec<String> = Vec::new();
                for sc in staged_deleted {
                    let Some(ref op) = sc.old_path else {
                        // Created & trashed within one debounce window (never existed in tree) -> clean no-op
                        continue;
                    };
                    if deleted_dir_ancestors
                        .iter()
                        .any(|anc| is_strict_descendant_path(op, anc))
                    {
                        continue;
                    }
                    if sc.is_dir {
                        deleted_dir_ids_to_count.push(sc.entry.file_id.clone());
                        overlay.mark_deleted_dir(sc.entry.file_id.clone());
                        deleted_dir_ancestors.push(op.clone());
                    } else {
                        overlay.mark_deleted_file(sc.entry.file_id.clone());
                    }
                    kept_deleted.push(sc);
                }
                let drive_id_owned = drive_id.to_string();
                let base_token_owned = base_token.clone();
                let (ov_back, cas_ok, final_paths, deleted_subtree_counts) = self
                    .db
                    .run_blocking(move |bdb| {
                        let cur_token = bdb
                            .get_drive(&drive_id_owned)?
                            .map(|d| d.start_page_token)
                            .unwrap_or_default();
                        if cur_token != base_token_owned {
                            return Ok((overlay, false, Vec::new(), HashMap::new()));
                        }
                        let final_paths =
                            overlay.resolve_node_paths_batch_cached(&bdb, &initial_node_ids)?;
                        let mut counts = HashMap::with_capacity(deleted_dir_ids_to_count.len());
                        for fid in deleted_dir_ids_to_count {
                            let c = bdb.count_subtree_files(&fid).unwrap_or(0);
                            counts.insert(fid, c);
                        }
                        Ok((overlay, true, final_paths, counts))
                    })
                    .await?;
                overlay = ov_back;
                if !cas_ok {
                    (Vec::new(), 0usize, false)
                } else {
                    let mut orphan_count = 0usize;
                    let mut resolved = Vec::with_capacity(staged_alive.len() + kept_deleted.len());
                    for (sc, new_path) in staged_alive.into_iter().zip(final_paths.into_iter()) {
                        if new_path.is_none() && sc.entry.node.is_some() {
                            orphan_count += 1;
                        }
                        resolved.push(ResolvedCloudChange {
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
                        resolved.push(ResolvedCloudChange {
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
                    (resolved, orphan_count, true)
                }
            };
            if !cas_ok_pass3 {
                continue;
            }

            let defer_token_advance = orphan_alive_count > 0;
            if orphan_alive_count > 0 && !dry_run {
                self.emit_log(
                    "WARN",
                    "TreeHealth",
                    format!(
                        "网盘 '{}' 增量更新在父链回查后仍有 {} 个无法解析的孤儿节点，已暂缓推进 start_page_token 防永久漏同步，建议执行一次「全量拉取目录树」校准",
                        drive.drive_name, orphan_alive_count
                    ),
                );
            }
            let mut rclone_hints: Vec<RcloneRefreshHint> = Vec::new();
            let mut alist_refresh_paths: Vec<(String, bool)> = Vec::new();
            for rc in &resolved_changes {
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

            let need_sync_rclone = should_use_sync_rclone_barrier(&tasks, &cfg);
            let mut deferred_rclone_alist = false;
            if !dry_run && !rclone_hints.is_empty() {
                if need_sync_rclone {
                    // Run Rclone barrier wait + Alist refresh OUTSIDE `drive_locks` while ensuring
                    // Rclone barrier completes BEFORE local-mount tasks read from mount.
                    self.dispatch_rclone_and_alist_refresh(
                        &cfg,
                        &rclone_hints,
                        &alist_refresh_paths,
                        true,
                    )
                    .await;
                    // Verify cursor was not advanced by another sync before running local task apply.
                    let cur_token = self
                        .db
                        .get_drive(drive_id)
                        .await?
                        .map(|d| d.start_page_token)
                        .unwrap_or_default();
                    if cur_token != base_token {
                        continue;
                    }
                } else {
                    deferred_rclone_alist = true;
                }
            }

            // Acquire `strm_dir_locks` for ALL effective task STRM roots (including absolute
            // `folder_mappings[*].strm_sub_dir` overrides and overlapping parent/child subtrees)
            // atomically BEFORE pre-apply CAS check and hold them across `apply_changes_to_task_with_pool_snapshot`
            // AND Step 10's CAS-checked `drive_locks` commit (strict ordering: `drive_incremental_locks` -> `strm_dir_locks` -> `drive_locks`).
            // This prevents concurrent full syncs or `approve_pending_batch` from racing on local disk
            // while keeping `drive_locks` free during disk/metadata I/O.
            let task_strm_dirs: Vec<PathBuf> = tasks
                .iter()
                .flat_map(Self::collect_task_strm_roots)
                .collect();
            let _fs_guards = self
                .lock_for_strm_dirs_cancellable(&task_strm_dirs, parent_ctrl)
                .await?;

            // Verify cursor was not advanced by another sync (e.g. full-tree rebuild) AND
            // pre-snapshot all `overlay` sibling/moved-dir SQLite reads under `drive_locks` so
            // `apply_changes_to_task_with_pool_snapshot` performs zero unlocked `gd_nodes` reads.
            let apply_snapshot = {
                let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                let drive_id_owned = drive_id.to_string();
                let base_token_owned = base_token.clone();
                let changes_for_snap = resolved_changes.clone();
                let ov_for_snap = overlay.clone();
                let snap_opt = self
                    .db
                    .run_blocking(move |bdb| {
                        let cur_token = bdb
                            .get_drive(&drive_id_owned)?
                            .map(|d| d.start_page_token)
                            .unwrap_or_default();
                        if cur_token != base_token_owned {
                            return Ok(None);
                        }
                        Ok(Some(Self::build_incremental_apply_snapshot(
                            &bdb,
                            &drive_id_owned,
                            &changes_for_snap,
                            &ov_for_snap,
                        )))
                    })
                    .await?;
                match snap_opt {
                    Some(snap) => snap,
                    None => {
                        drop(_drive_guard);
                        drop(_fs_guards);
                        continue;
                    }
                }
            };

            // Apply changes to tasks (disk I/O + metadata downloads/uploads) OUTSIDE `drive_locks`
            // while `_fs_guards` serializes local disk writers per `strm_output_dir` / mapping root.
            // All SQLite reads were pre-snapshotted above, and all SQLite mutations (`PendingApprovalBatch`
            // and uploaded metadata `CloudNode`s) are deferred until Step 10's CAS-checked `drive_locks` commit.
            let mut all_reports = Vec::new();
            let mut task_updates: Vec<(SyncTask, SyncExecutionStats)> = Vec::new();
            let mut pending_downstream: Vec<PendingTaskDownstream> = Vec::new();
            let mut pending_approval_batches: Vec<PendingApprovalBatch> = Vec::new();
            let mut uploaded_meta_nodes: Vec<CloudNode> = Vec::new();
            let mut cached_read_pool: Option<ResolvedReadPool> = None;
            for mut task in tasks.clone() {
                let (rep, pd, maybe_batch, mut up_nodes) = self
                    .apply_changes_to_task_with_pool_snapshot(
                        &task,
                        &acc,
                        &drive,
                        &resolved_changes,
                        &apply_snapshot,
                        &cfg,
                        trigger_source,
                        dry_run,
                        &mut cached_read_pool,
                    )
                    .await?;
                if let Some(pd) = pd {
                    pending_downstream.push(pd);
                }
                if let Some(batch) = maybe_batch {
                    pending_approval_batches.push(batch);
                }
                uploaded_meta_nodes.append(&mut up_nodes);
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
                if !dry_run && has_effective_activity {
                    task.last_run_at = Some(Utc::now());
                    task.last_status = format!(
                        "{}: +{} / ~{} / -{} STRM",
                        trigger_source, rep.strm_created, rep.strm_updated, rep.strm_deleted
                    );
                    task_updates.push((task, rep.clone()));
                }
                all_reports.push(rep);
            }

            // Atomic single-transaction CAS-checked commit under short `drive_locks`:
            // verify `start_page_token == base_token`, then persist ALL staged node mutations
            // (including uploaded metadata nodes), `PendingApprovalBatch` rows, AND advance
            // `start_page_token` together ONLY AFTER every task succeeded.
            if !dry_run {
                let committed = {
                    let _drive_guard = lock_mutex_cancellable(&lock, parent_ctrl).await?;
                    let cur_token = self
                        .db
                        .get_drive(drive_id)
                        .await?
                        .map(|d| d.start_page_token)
                        .unwrap_or_default();
                    if cur_token != base_token {
                        false
                    } else {
                        for up_node in uploaded_meta_nodes {
                            overlay.upsert(up_node);
                        }
                        let ordered_upserts = overlay.ordered_upserts();
                        let deleted_dir_ids = overlay.deleted_dir_ids;
                        let deleted_file_ids = overlay.deleted_file_ids;
                        let drive_id_owned = drive_id.to_string();
                        let token_opt = if defer_token_advance {
                            None
                        } else {
                            Some(new_token.clone())
                        };
                        let batches_to_save = pending_approval_batches;
                        let updates_to_save = task_updates;
                        let metrics_info: Vec<(bool, u128)> = updates_to_save
                            .iter()
                            .map(|(_, rep)| (!rep.errors.is_empty(), rep.duration_ms))
                            .collect();
                        self.db
                            .run_blocking_write(move |db| {
                                db.commit_incremental_batch(
                                    &drive_id_owned,
                                    &ordered_upserts,
                                    &deleted_dir_ids,
                                    &deleted_file_ids,
                                    token_opt.as_deref(),
                                )?;
                                for batch in &batches_to_save {
                                    db.save_pending_approval(batch)?;
                                }
                                for (task, rep) in &updates_to_save {
                                    let _ = db.upsert_task(task);
                                    let _ = db.append_history(rep);
                                }
                                Ok(())
                            })
                            .await?;
                        for (has_err, dur_ms) in metrics_info {
                            let outcome = if has_err { "error" } else { "success" };
                            crate::metrics::record_sync_run(
                                "incremental",
                                outcome,
                                dur_ms as f64 / 1000.0,
                            );
                        }
                        true
                    }
                };
                if !committed {
                    // Another sync or full-tree commit advanced the cursor during the unlocked window;
                    // drop `_fs_guards` and retry cleanly from the latest token without having
                    // persisted any stale overlay, uploaded nodes, or PendingApprovalBatch rows.
                    drop(_fs_guards);
                    continue;
                }
                if trigger_source != "WorkflowIncremental" {
                    let total_created: usize = all_reports.iter().map(|r| r.strm_created).sum();
                    let total_deleted: usize = all_reports.iter().map(|r| r.strm_deleted).sum();
                    let any_cb = all_reports.iter().any(|r| r.circuit_breaker_triggered);
                    self.emit_internal_event(
                        "drive_push_completed",
                        Some(drive_id.to_string()),
                        None,
                        serde_json::json!({
                            "drive_id": drive_id,
                            "drive_name": drive.drive_name,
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
                                "drive_name": drive.drive_name,
                            }),
                        );
                    }
                }
            }

            // Release `_fs_guards` and `drive_incremental_locks` BEFORE deferred Rclone/Alist and downstream dispatch!
            drop(_fs_guards);
            drop(inc_guard.take());

            if deferred_rclone_alist {
                self.dispatch_rclone_and_alist_refresh(
                    &cfg,
                    &rclone_hints,
                    &alist_refresh_paths,
                    false,
                )
                .await;
            }

            if !pending_downstream.is_empty() {
                self.dispatch_pending_downstream(pending_downstream).await;
            }

            return Ok(all_reports);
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
        Ok(Vec::new())
    }

    pub(super) async fn dispatch_rclone_and_alist_refresh(
        &self,
        cfg: &AppConfig,
        rclone_hints: &[RcloneRefreshHint],
        alist_refresh_paths: &[(String, bool)],
        sync_barrier: bool,
    ) {
        let rclone_fut = async {
            let rc_logs = self
                .dispatcher
                .notify_rclone(
                    &cfg.rclone_shared_mappings,
                    &cfg.rclone_targets,
                    rclone_hints,
                    sync_barrier,
                )
                .await;
            let did_rclone = !rc_logs.is_empty();
            for msg in rc_logs {
                self.emit_log("INFO", "Rclone", msg);
            }
            if sync_barrier && did_rclone && cfg.server.rclone_wait_seconds > 0 {
                tokio::time::sleep(Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)))
                    .await;
            }
        };
        let alist_fut = async {
            for msg in self
                .dispatcher
                .notify_alist(&cfg.alist_targets, alist_refresh_paths)
                .await
            {
                self.emit_log("INFO", "Alist", msg);
            }
        };
        tokio::join!(rclone_fut, alist_fut);
    }
}
