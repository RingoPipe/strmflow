mod fetch;
mod two_phase;
mod window_reconcile;

#[cfg(test)]
pub(super) use window_reconcile::TreeWindowReconcileContext;

use super::helpers::is_pure_attribute_touch;
use super::incremental::PendingTaskDownstream;
use super::locks::lock_mutex_cancellable;
use super::overlay::StagedTreeOverlay;
use super::SyncCoordinator;
use crate::db::{BlockingReadDb, BlockingWriteDb};
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};

pub(super) struct TreeRebuildOutcome {
    pub(super) drive: DriveRecord,
    pub(super) token_before: String,
    pub(super) window_change_count: usize,
    pub(super) needs_reconcile: bool,
    pub(super) rclone_hints: Vec<RcloneRefreshHint>,
    pub(super) changed_paths: Vec<String>,
    pub(super) has_unresolved_delete: bool,
    pub(super) pending_window_token: Option<String>,
    pub(super) deferred_window_changes: Vec<DriveChangeEntry>,
}

impl SyncCoordinator {
    /// Synchronously registers the `tree_pull` ActiveJob before spawning so `/api/jobs/active`
    /// already contains the job before HTTP 200 returns. Returns `Ok(false)` if already pulling.
    pub async fn spawn_pull_drive_full_tree(&self, drive_id: &str) -> Result<bool> {
        self.spawn_pull_drive_full_tree_ex(drive_id, false).await
    }

    pub async fn spawn_pull_drive_full_tree_ex(
        &self,
        drive_id: &str,
        continue_calibrate: bool,
    ) -> Result<bool> {
        let action_label = if continue_calibrate {
            "全量拉取目录树（续探）"
        } else {
            "全量拉取目录树"
        };
        let init_phase = "正在准备从 Google Drive 拉取节点列表...";
        let Some(job_guard) =
            self.try_begin_unique_job("tree_pull", drive_id, drive_id, action_label, init_phase)
        else {
            return Ok(false);
        };
        let drive = self
            .db
            .get_drive(drive_id)
            .await?
            .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id))?;
        self.update_job_metadata(job_guard.id(), &drive.drive_name, init_phase);
        let coord = self.clone();
        let did = drive.drive_id.clone();
        Ok(self.spawn_background_task(async move {
            let _guard = job_guard;
            let jid = _guard.id().to_string();
            if let Err(e) =
                pull_drive_full_tree_with_job(&coord, &did, Some(&jid), continue_calibrate, None)
                    .await
            {
                coord.emit_log(
                    "ERROR",
                    "TreeSync",
                    format!("拉取目录树失败 ({}): {}", did, e),
                );
            }
        }))
    }

    pub async fn pull_drive_full_tree(&self, drive_id: &str) -> Result<DriveRecord> {
        self.pull_drive_full_tree_with_control(drive_id, None).await
    }

    pub async fn pull_drive_full_tree_with_control(
        &self,
        drive_id: &str,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<DriveRecord> {
        pull_drive_full_tree_with_job(self, drive_id, None, false, parent_ctrl).await
    }

    pub(super) async fn pull_drive_full_tree_two_phase_with_control(
        &self,
        drive_id: &str,
        existing_job_id: Option<&str>,
        continue_calibrate: bool,
        defer_window_token: bool,
        maintenance_lock_held: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<Option<TreeRebuildOutcome>> {
        two_phase::pull_drive_full_tree_two_phase_with_control(
            self,
            drive_id,
            existing_job_id,
            continue_calibrate,
            defer_window_token,
            maintenance_lock_held,
            parent_ctrl,
        )
        .await
    }

    pub(super) fn stage_window_changes(
        db: &BlockingReadDb,
        coalesced: Vec<DriveChangeEntry>,
    ) -> Result<(StagedTreeOverlay, Vec<RcloneRefreshHint>, Vec<String>, bool)> {
        stage_window_changes(db, coalesced)
    }

    /// Wave 1 compatibility shim for untouched `full_sync.rs` (migrated in Wave 3).
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn reconcile_tree_rebuild_window_with_control(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
        healthy_tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        allow_window_commit: bool,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        let (reconcile_all_ok, _reports, pending_downstream) =
            window_reconcile::reconcile_tree_rebuild_window_with_reports(
                self,
                window_reconcile::TreeWindowReconcileContext {
                    drive_id,
                    drive_name,
                    expected_token_before,
                    deferred_window_changes,
                    pending_window_token,
                    healthy_tasks,
                    cfg,
                    allow_window_commit,
                    parent_ctrl,
                },
            )
            .await?;
        Ok((reconcile_all_ok, pending_downstream))
    }

    pub(super) async fn reconcile_tasks_after_tree_rebuild(
        &self,
        drive_id: &str,
        outcome: TreeRebuildOutcome,
        tasks: Vec<SyncTask>,
        cfg: &AppConfig,
        parent_ctrl: Option<&JobControl>,
    ) -> Result<(bool, Vec<SyncExecutionStats>, Vec<PendingTaskDownstream>)> {
        window_reconcile::reconcile_tasks_after_tree_rebuild(
            self,
            drive_id,
            outcome,
            tasks,
            cfg,
            parent_ctrl,
        )
        .await
    }

    #[cfg(test)]
    pub(super) async fn commit_tree_pull_window_locked(
        &self,
        drive: DriveRecord,
        t0: std::time::Instant,
        token_before: String,
        defer_window_token: bool,
        window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
    ) -> Result<TreeRebuildOutcome> {
        two_phase::commit_tree_pull_window_locked(
            self,
            drive,
            t0,
            token_before,
            defer_window_token,
            window_fetch_res,
        )
        .await
    }

    #[cfg(test)]
    pub(super) async fn commit_deferred_window_changes_cas_locked(
        &self,
        drive_id: &str,
        drive_name: &str,
        expected_token_before: &str,
        deferred_window_changes: Vec<DriveChangeEntry>,
        pending_window_token: Option<&str>,
    ) -> Result<bool> {
        commit_deferred_window_changes_cas_locked(
            self,
            drive_id,
            drive_name,
            expected_token_before,
            deferred_window_changes,
            pending_window_token,
        )
        .await
    }

    #[cfg(test)]
    pub(super) async fn reconcile_tree_rebuild_window(
        &self,
        ctx: TreeWindowReconcileContext<'_>,
    ) -> Result<(bool, Vec<PendingTaskDownstream>)> {
        let (ok, _reports, pd) =
            window_reconcile::reconcile_tree_rebuild_window_with_reports(self, ctx).await?;
        Ok((ok, pd))
    }

    #[cfg(test)]
    pub(super) fn apply_window_changes_to_db(
        db: &BlockingWriteDb,
        drive_id: &str,
        coalesced: Vec<DriveChangeEntry>,
        token_to_commit: Option<&str>,
    ) -> Result<(Vec<RcloneRefreshHint>, Vec<String>, bool)> {
        apply_window_changes_to_db(db, drive_id, coalesced, token_to_commit)
    }

    #[cfg(test)]
    pub(super) fn select_affected_tasks_for_window_changes(
        tasks: &[SyncTask],
        drive_name: &str,
        changed_paths: &[String],
        has_unresolved_delete: bool,
    ) -> Vec<SyncTask> {
        select_affected_tasks_for_window_changes(
            tasks,
            drive_name,
            changed_paths,
            has_unresolved_delete,
        )
    }
}

pub(super) async fn pull_drive_full_tree_with_job(
    coord: &SyncCoordinator,
    drive_id: &str,
    existing_job_id: Option<&str>,
    continue_calibrate: bool,
    parent_ctrl: Option<&JobControl>,
) -> Result<DriveRecord> {
    let job_ctrl = existing_job_id.and_then(|jid| coord.get_job_control(jid));
    if let (Some(p), Some(ctrl)) = (parent_ctrl, job_ctrl.as_ref()) {
        p.link_child(ctrl);
    }
    let effective_ctrl = job_ctrl.as_deref().or(parent_ctrl);

    let maint_lock = coord.maintenance_lock_for_drive(drive_id);
    let _maint_guard = lock_mutex_cancellable(&maint_lock, effective_ctrl).await?;

    let drive = coord
        .db
        .get_drive(drive_id)
        .await?
        .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id))?;
    let had_prior_token = !drive.start_page_token.trim().is_empty();

    let Some(outcome) = two_phase::pull_drive_full_tree_two_phase_with_control(
        coord,
        drive_id,
        existing_job_id,
        continue_calibrate,
        had_prior_token,
        true,
        effective_ctrl,
    )
    .await?
    else {
        return Ok(drive);
    };
    if effective_ctrl.is_some_and(|c| c.is_cancelled()) {
        bail!("任务已取消");
    }

    let fallback_drive = outcome.drive.clone();
    let pending_downstream = window_reconcile::reconcile_post_pull_window(
        coord,
        drive_id,
        had_prior_token,
        outcome,
        effective_ctrl,
    )
    .await?;

    drop(_maint_guard);

    // Dispatch downstream Emby, webhook, and broadcast notifications OUTSIDE `drive_locks`.
    if !pending_downstream.is_empty() {
        coord.dispatch_pending_downstream(pending_downstream).await;
    }

    Ok(coord
        .db
        .get_drive(drive_id)
        .await?
        .unwrap_or(fallback_drive))
}

/// Read-only staging of window changes against `db` without mutating SQLite.
pub(super) fn stage_window_changes(
    db: &BlockingReadDb,
    coalesced: Vec<DriveChangeEntry>,
) -> Result<(StagedTreeOverlay, Vec<RcloneRefreshHint>, Vec<String>, bool)> {
    let mut rclone_hints = Vec::new();
    let mut changed_paths = Vec::new();
    let mut has_unresolved_delete = false;
    let mut overlay = StagedTreeOverlay::default();
    let mut alive: Vec<(DriveChangeEntry, Option<String>, bool, String, i64)> = Vec::new();
    let mut deleted: Vec<(DriveChangeEntry, Option<String>, bool)> = Vec::new();

    let coalesced_ids: Vec<&str> = coalesced.iter().map(|ch| ch.file_id.as_str()).collect();
    let mut old_snapshots = db.get_nodes_with_paths_batch(&coalesced_ids)?;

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
        let (old_md5, old_size) = old_node
            .as_ref()
            .map(|o| (o.md5_checksum.clone(), o.size))
            .unwrap_or_default();
        if ch.removed_or_trashed {
            deleted.push((ch, old_path, is_dir));
        } else {
            alive.push((ch, old_path, is_dir, old_md5, old_size));
        }
    }

    for (ch, _, _, _, _) in &alive {
        if let Some(ref node) = ch.node {
            overlay.upsert(node.clone());
        }
    }
    for (ch, old_path, is_dir, old_md5, old_size) in alive {
        let new_path = if let Some(ref node) = ch.node {
            overlay.resolve_node_path_cached(db, &node.id)?
        } else {
            None
        };
        if is_pure_attribute_touch(
            is_dir,
            old_path.as_deref(),
            new_path.as_deref(),
            &old_md5,
            old_size,
            ch.node.as_ref(),
        ) {
            continue;
        }
        if let Some(op) = old_path {
            changed_paths.push(op.clone());
            rclone_hints.push(RcloneRefreshHint {
                path: op,
                is_dir,
                is_deleted: true,
            });
        }
        if let Some(np) = new_path {
            changed_paths.push(np.clone());
            rclone_hints.push(RcloneRefreshHint {
                path: np,
                is_dir,
                is_deleted: false,
            });
        }
    }

    for (ch, old_path, is_dir) in deleted {
        if let Some(op) = old_path {
            changed_paths.push(op.clone());
            rclone_hints.push(RcloneRefreshHint {
                path: op,
                is_dir,
                is_deleted: true,
            });
            if is_dir {
                overlay.mark_deleted_dir(ch.file_id);
            } else {
                overlay.mark_deleted_file(ch.file_id);
            }
        } else {
            has_unresolved_delete = true;
            overlay.mark_deleted_file(ch.file_id);
        }
    }

    Ok((overlay, rclone_hints, changed_paths, has_unresolved_delete))
}

pub(super) fn apply_window_changes_to_db(
    db: &BlockingWriteDb,
    drive_id: &str,
    coalesced: Vec<DriveChangeEntry>,
    token_to_commit: Option<&str>,
) -> Result<(Vec<RcloneRefreshHint>, Vec<String>, bool)> {
    let (overlay, rclone_hints, changed_paths, has_unresolved_delete) =
        stage_window_changes(db, coalesced)?;
    let ordered = overlay.ordered_upserts();
    db.commit_incremental_batch(
        drive_id,
        &ordered,
        &overlay.deleted_dir_ids,
        &overlay.deleted_file_ids,
        token_to_commit,
        &crate::db::IncrementalCommitSideEffects::default(),
    )?;

    Ok((rclone_hints, changed_paths, has_unresolved_delete))
}

/// Caller MUST hold `coord.lock_for_drive(drive_id)`.
pub(super) async fn commit_deferred_window_changes_cas_locked(
    coord: &SyncCoordinator,
    drive_id: &str,
    drive_name: &str,
    expected_token_before: &str,
    deferred_window_changes: Vec<DriveChangeEntry>,
    pending_window_token: Option<&str>,
) -> Result<bool> {
    let cur_token = coord
        .db
        .get_drive(drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != expected_token_before {
        coord.emit_log(
            "INFO",
            "TreeRebuildReconcile",
            format!(
                "网盘 '{}' 建树窗口期已有并发增量同步将游标推进至 {}（原基准 {}），跳过重复应用窗口变更与回退游标",
                drive_name, cur_token, expected_token_before
            ),
        );
        return Ok(false);
    }
    if !deferred_window_changes.is_empty() || pending_window_token.is_some() {
        let drive_id_owned = drive_id.to_string();
        let wtok_owned = pending_window_token.map(str::to_string);
        coord
            .db
            .run_blocking_write(move |db| {
                apply_window_changes_to_db(
                    &db,
                    &drive_id_owned,
                    deferred_window_changes,
                    wtok_owned.as_deref(),
                )
            })
            .await?;
    }
    Ok(true)
}

pub(super) fn select_affected_tasks_for_window_changes(
    tasks: &[SyncTask],
    drive_name: &str,
    changed_paths: &[String],
    has_unresolved_delete: bool,
) -> Vec<SyncTask> {
    if has_unresolved_delete {
        return tasks.to_vec();
    }
    tasks
        .iter()
        .filter(|t| {
            let mappings = t.effective_mappings();
            mappings.iter().any(|m| {
                let prefix = SyncCoordinator::normalize_monitor_prefix(drive_name, &m.cloud_path);
                changed_paths
                    .iter()
                    .any(|cp| SyncCoordinator::strip_monitor_scope(cp, &prefix).is_some())
            })
        })
        .cloned()
        .collect()
}
