use super::super::super::overlay::{IncrementalApplySnapshot, ResolvedCloudChange};
use super::super::super::SyncCoordinator;
use super::super::breaker::evaluate_planned_deletes_circuit_breaker;
use super::super::classify::classify_mapping_changes;
use super::super::deletes::probe_pending_file_deletes;
use super::super::state::{
    PrevalidatedStrmCreates, TaskApplyEnv, TaskApplyPlan, TaskApplyRules, TaskLocalApplyOutput,
};
use super::super::strm_stage::{
    execute_strm_create_candidates, prevalidate_strm_create_candidates,
    resolve_strm_candidate_slots, stage_create_candidates,
};
use crate::models::*;
use anyhow::Result;
use std::path::PathBuf;
use std::time::Instant;

/// Pre-commit planning and guard phase (run under per-task `strm_dir_locks`):
/// classifies changes, pre-validates eligible STRM create targets, evaluates the delete
/// circuit breaker against SQLite history, and stages metadata transfers without mutating
/// local STRM files or recording delete-ledger entries.
pub(in super::super) async fn plan_task_local_changes_snapshot(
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
