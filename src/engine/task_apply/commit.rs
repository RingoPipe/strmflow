use super::super::incremental::PendingTaskDownstream;
use super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::super::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use super::breaker::evaluate_planned_deletes_circuit_breaker;
use super::classify::classify_mapping_changes;
use super::deletes::{probe_pending_file_deletes, run_blocking_local_deletes};
use super::state::{
    CandidateEventSlot, DeferredApprovalTelemetry, LocalDeleteConfig, PrevalidatedStrmCreates,
    TaskApplyEnv, TaskApplyPlan, TaskApplyRules, TaskLocalApplyOutput,
};
use super::strm_stage::{
    execute_strm_create_candidates, prevalidate_strm_create_candidates,
    resolve_meta_candidate_slots, resolve_strm_candidate_slots, stage_create_candidates,
};
use crate::models::*;
use anyhow::{anyhow, Result};
use std::path::PathBuf;
use std::time::Instant;

/// Pre-commit planning and guard phase (run under per-task `strm_dir_locks`):
/// classifies changes, pre-validates eligible STRM create targets, evaluates the delete
/// circuit breaker against SQLite history, and stages metadata transfers without mutating
/// local STRM files or recording delete-ledger entries.
pub(super) async fn plan_task_local_changes_snapshot(
    coord: &SyncCoordinator,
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
        classify_mapping_changes(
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

    let mut prevalidated_strms = prevalidate_strm_create_candidates(
        &plan.create_candidates,
        &rules,
        &plan.pending_strm_deletes,
        &plan.pending_folder_deletes,
    )
    .await?;
    let (deferred_pending_approval, triggered_cb_log) = evaluate_planned_deletes_circuit_breaker(
        coord,
        task,
        dry_run,
        prevalidated_strms.verified_planned_creates,
        &mut stats,
        &mut plan,
    )
    .await?;
    if !dry_run && !stats.circuit_breaker_triggered {
        probe_pending_file_deletes(&mut plan, &mut stats).await?;
    }

    let (mut candidate_events, mut pending_meta_dls, pending_meta_ups, pending_oversized_meta) =
        stage_create_candidates(
            &env,
            &mut stats,
            &plan,
            &prevalidated_strms.strm_slot_by_cand,
        )
        .await?;

    let strms_applied_pre_commit = if !plan.has_local_deletes() {
        let strm_events = execute_strm_create_candidates(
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
        resolve_strm_candidate_slots(&mut candidate_events, strm_events);
        true
    } else {
        false
    };

    if !dry_run && !pending_meta_dls.is_empty() {
        SyncCoordinator::snapshot_pending_meta_dl_parents(&mut pending_meta_dls).await?;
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

pub(super) fn emit_deferred_approval_telemetry(
    coord: &SyncCoordinator,
    items: &[DeferredApprovalTelemetry],
) {
    for item in items {
        if let Some((reason, ref msg)) = item.triggered_cb_log {
            crate::metrics::record_circuit_breaker_trigger("incremental", reason.as_str());
            coord.emit_log("WARN", "DeleteGuard", msg);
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
            coord.emit_log("WARN", "OversizedMetaGuard", msg);
        } else if item.silent_ignored_oversized > 0 {
            crate::metrics::record_oversized_meta_action("silent_ignored");
            tracing::info!(
                task_id = %item.task_id,
                skipped = item.silent_ignored_oversized,
                limit_mb = item.max_meta_size_mb,
                "Silently ignored oversized metadata files because approval reminders are disabled"
            );
            coord.emit_log(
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

fn build_approval_telemetry(
    task: &SyncTask,
    dry_run: bool,
    skip_local_deletes: bool,
    local_out: &mut TaskLocalApplyOutput,
) -> Option<DeferredApprovalTelemetry> {
    let triggered_cb_log = local_out.triggered_cb_log.take();
    let oversized_meta_log = local_out.oversized_meta_log.take();
    if dry_run || skip_local_deletes {
        return None;
    }
    let silent_ignored_oversized = if oversized_meta_log.is_none()
        && local_out.stats.meta_oversize_skipped > 0
        && !task.oversized_meta_approval_enabled
    {
        local_out.stats.meta_oversize_skipped
    } else {
        0
    };
    if triggered_cb_log.is_some() || oversized_meta_log.is_some() || silent_ignored_oversized > 0 {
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
}

/// Local filesystem apply phase (run under per-task `strm_dir_locks` before atomic CAS
/// commit): executes local deletes (unless `skip_local_deletes` is set on a deferred window),
/// then deferred STRM creates, then moves staged metadata downloads into place, and returns
/// actual net STRM deletes plus deferred approval telemetry so the caller only emits approval
/// logs/metrics after SQLite actually persists `pending_approvals`.
pub(super) async fn apply_committed_task_local_changes(
    coord: &SyncCoordinator,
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
    let approval_telemetry =
        build_approval_telemetry(task, dry_run, skip_local_deletes, &mut local_out);

    if !skip_local_deletes || local_out.strms_applied_pre_commit {
        if let Some(ref mut staged_batch) = local_out.staged_meta_downloads {
            staged_batch.prune_concurrently_deleted_parents().await?;
        }
    }

    if !skip_local_deletes && local_out.plan.has_local_deletes() {
        let del_res = run_blocking_local_deletes(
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
        let sample_room = MAX_SAMPLE_ACTIONS.saturating_sub(local_out.stats.sample_actions.len());
        local_out
            .stats
            .sample_actions
            .extend(del_res.sample_actions.into_iter().take(sample_room));
        local_out.stats.errors.extend(del_res.errors);
        local_out.plan.downstream_events.extend(del_res.events);
    }

    if !skip_local_deletes && !local_out.strms_applied_pre_commit {
        let strm_events = execute_strm_create_candidates(
            dry_run,
            &mut local_out.stats,
            &mut local_out.plan,
            local_out.prevalidated_strms,
        )
        .await?;
        resolve_strm_candidate_slots(&mut local_out.candidate_events, strm_events);
    }

    if let Some(mut staged_batch) = local_out.staged_meta_downloads.take() {
        if skip_local_deletes && !local_out.strms_applied_pre_commit {
            staged_batch.cleanup_async().await;
        } else {
            let dl_outcome =
                SyncCoordinator::commit_staged_meta_downloads(staged_batch, None).await;
            local_out.stats.meta_downloaded += dl_outcome.downloaded;
            local_out.stats.errors.extend(dl_outcome.errors);
            resolve_meta_candidate_slots(&mut local_out.candidate_events, dl_outcome.events);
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

    append_created_or_moved_dir_events(&mut local_out.plan).await?;
    local_out.stats.duration_ms = local_out.t0.elapsed().as_millis();

    let pending_downstream = build_task_apply_downstream(
        coord,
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
    coord: &SyncCoordinator,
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
        coord
            .record_downstream_media_activities(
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
