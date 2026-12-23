use super::super::incremental::PendingTaskDownstream;
use super::super::lifecycle::ActiveJobGuard;
use super::super::SyncCoordinator;
use super::finalize;
use super::local_meta;
use super::mappings;
use super::meta_transfer::{self, DeferredMetaPhaseTarget};
use super::orphan;
use super::snapshot;
use super::state::{FullSyncBodyArgs, FullSyncRules, FullSyncRunCtx, FullSyncRunState};
use crate::job_control::JobControl;
use crate::models::{SyncExecutionStats, SyncTask, SyncTriggerMode};
use anyhow::Result;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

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

pub(super) async fn run_full_sync_body_unmetered(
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
    let mappings_list = task.effective_mappings();
    let mut snapshot = snapshot::load_full_sync_snapshot(
        coord,
        &task,
        mode,
        &mappings_list,
        drive_lock_held,
        window_overlay,
        &task_ctrl,
    )
    .await?;

    Box::pin(mappings::reconcile_full_sync_mappings(
        coord,
        &task,
        &run_ctx,
        &base_strm_root,
        &mappings_list,
        &mut snapshot,
        &mut state,
    ))
    .await?;

    let deferred_target = DeferredMetaPhaseTarget {
        task: &task,
        base_strm_root: &base_strm_root,
        task_strm_roots: &task_strm_roots,
        mappings: &mappings_list,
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

    Box::pin(
        meta_transfer::execute_deferred_full_sync_local_meta_uploads(
            coord, &task, &run_ctx, &snapshot, &mut state,
        ),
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
