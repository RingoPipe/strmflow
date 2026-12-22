#![warn(clippy::too_many_lines)]

mod finalize;
mod local_meta;
mod local_scan;
mod meta_transfer;
mod orphan;
mod snapshot;
mod state;
mod tree_reconcile;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

#[cfg(test)]
pub(super) use local_scan::build_full_local_oversized_meta_item_key;
pub(super) use state::FullSyncBodyArgs;
#[cfg(test)]
pub(super) use state::{LocalOnlyMetaItem, OrphanScanResult, PreloadedSubtree};

use super::incremental::PendingTaskDownstream;
use super::lifecycle::ActiveJobGuard;
use super::overlay::StagedTreeOverlay;
use super::SyncCoordinator;
use crate::job_control::JobControl;
use crate::models::*;
#[cfg(test)]
use crate::path_utils::PathLookupSet;
use anyhow::{anyhow, Result};
use meta_transfer::DeferredMetaPhaseTarget;
use state::{FullSyncRules, FullSyncRunCtx, FullSyncRunState, FullSyncSnapshot, TreeMappingTarget};
#[cfg(test)]
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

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
        Box::pin(run_full_sync_body_unmetered(self, args)).await
    }

    #[cfg(test)]
    pub(super) fn scan_orphan_files_blocking(
        roots: &[(PathBuf, String)],
        expected_strms: &PathLookupSet,
        expected_metas: &PathLookupSet,
        meta_exts: &HashSet<String>,
        ctrl: &JobControl,
    ) -> (state::OrphanScanResult, bool) {
        orphan::scan_orphan_files_blocking(roots, expected_strms, expected_metas, meta_exts, ctrl)
    }

    #[cfg(test)]
    pub(super) fn populate_folder_id_cache(
        folder_id_cache: &mut HashMap<String, Option<String>>,
        mapping_cloud_path: &str,
        preloaded: &PreloadedSubtree,
    ) {
        snapshot::populate_folder_id_cache(folder_id_cache, mapping_cloud_path, preloaded);
    }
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
    coord: &SyncCoordinator,
    task: &SyncTask,
    friendly_action: &str,
    existing_job: Option<(String, Arc<JobControl>)>,
) -> (Option<ActiveJobGuard>, String, Arc<JobControl>) {
    if let Some((jid, ctrl)) = existing_job {
        return (None, jid, ctrl);
    }
    let g = coord.begin_job(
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

async fn run_full_sync_body_unmetered(
    coord: &SyncCoordinator,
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
    let friendly_action = full_sync_friendly_action(mode, dry_run, mode_override);
    let (_owned_task_job, task_job_id, task_ctrl) =
        setup_full_sync_job(coord, &task, friendly_action, existing_job);

    let t0 = Instant::now();
    let mode_label = mode_override.unwrap_or(match mode {
        SyncTriggerMode::FullLocal => "full_local",
        _ => "full_tree",
    });
    let mut state = FullSyncRunState::new(&task, mode_label, dry_run, pre_sync_tree_notice);
    coord.update_job_progress(
        &task_job_id,
        "正在扫描目录树并对账 STRM...".to_string(),
        0,
        None,
    );
    if !skip_empty_history {
        coord.emit_log(
            "INFO",
            "TaskSync",
            format!("任务 '{}' 开始执行「{}」...", task.name, friendly_action),
        );
    }

    let base_strm_root = PathBuf::from(&task.strm_output_dir);
    let task_strm_roots = SyncCoordinator::collect_task_strm_roots(&task);
    // Strict lock ordering: `strm_dir_locks` -> `drive_locks`.
    // Dry runs never mutate local files and must not acquire exclusive directory locks.
    let mut fs_guard = if !dry_run && !drive_lock_held && !task_strm_roots.is_empty() {
        Some(
            coord
                .lock_for_strm_dirs_cancellable(&task_strm_roots, Some(&task_ctrl))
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
    let mut snapshot = snapshot::load_full_sync_snapshot(
        coord,
        &task,
        mode,
        &mappings,
        drive_lock_held,
        window_overlay,
        &task_ctrl,
    )
    .await?;

    Box::pin(reconcile_full_sync_mappings(
        coord,
        &task,
        &run_ctx,
        &base_strm_root,
        &mappings,
        &mut snapshot,
        &mut state,
    ))
    .await?;

    let deferred_target = DeferredMetaPhaseTarget {
        task: &task,
        base_strm_root: &base_strm_root,
        task_strm_roots: &task_strm_roots,
        mappings: &mappings,
    };
    Box::pin(meta_transfer::run_deferred_mapping_meta_phase(
        coord,
        &run_ctx,
        &deferred_target,
        &mut snapshot,
        &mut state,
        &mut fs_guard,
    ))
    .await?;

    let orphans = orphan::scan_orphan_files(coord, &task, &rules, &task_ctrl, &mut state).await?;
    let mut pending_approval = orphan::execute_or_guard_orphan_strms(
        coord,
        &task,
        &run_ctx,
        orphans.expected_strm_count,
        orphans.stale_strms,
        &mut state,
    )
    .await?;
    local_meta::reconcile_local_only_metadata(
        coord,
        &task,
        &run_ctx,
        &snapshot,
        orphans.local_only_metas,
        &mut pending_approval,
        &mut state,
    )
    .await?;
    if let Some((batch, trigger_reason)) = pending_approval {
        orphan::persist_full_sync_pending_approval(
            coord,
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

    meta_transfer::execute_deferred_full_sync_local_meta_uploads(
        coord, &task, &run_ctx, &snapshot, &mut state,
    )
    .await?;

    state.stats.duration_ms = t0.elapsed().as_millis();
    let was_cancelled = state.was_cancelled;
    let (stats, pending_downstream) = Box::pin(finalize::finalize_full_sync_run(
        coord, &mut task, cfg, &run_ctx, state,
    ))
    .await?;
    Ok((stats, pending_downstream, was_cancelled))
}

async fn reconcile_full_sync_mappings(
    coord: &SyncCoordinator,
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
        let m_strm_root =
            SyncCoordinator::resolve_mapping_strm_root(base_strm_root, &m.strm_sub_dir);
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
            SyncCoordinator::resolve_mapping_mount_root(task, drive_name_str, m);

        if ctx.mode == SyncTriggerMode::FullLocal {
            local_scan::run_full_local_mapping_scan(
                coord,
                task,
                &scoped_task,
                &m_strm_root,
                ctx,
                state,
            )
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
            tree_reconcile::run_full_tree_mapping_reconcile(
                coord,
                &scoped_task,
                &target,
                preloaded,
                ctx,
                state,
            )
            .await?;
        }
    }
    Ok(())
}
