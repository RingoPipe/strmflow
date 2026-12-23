use super::super::incremental::PendingBroadcast;
use super::super::locks::StrmDirLockManager;
use super::super::{CircuitBreakerReason, CircuitBreakerScanRequirement, SyncCoordinator};
use super::state::TaskApplyPlan;
use crate::metadata::{count_surviving_main_strms, count_surviving_main_strms_up_to};
use crate::models::*;
use anyhow::{anyhow, Result};
use chrono::Utc;
use std::collections::HashSet;
use std::path::PathBuf;
use uuid::Uuid;

pub(super) fn dedupe_and_prune_strm_roots(roots: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut keyed: Vec<(String, PathBuf)> = roots
        .into_iter()
        .filter_map(|root| {
            let key = SyncCoordinator::normalize_strm_dir_key(&root);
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
            let strm_roots = dedupe_and_prune_strm_roots(raw_roots);
            tokio::task::spawn_blocking(move || {
                let mut total = 0usize;
                for root in &strm_roots {
                    let remaining = disk_limit.saturating_sub(total);
                    if remaining == 0 {
                        break;
                    }
                    total = total
                        .saturating_add(count_surviving_main_strms_up_to(root, Some(remaining)));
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
            let strm_roots = dedupe_and_prune_strm_roots(raw_roots);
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

pub(super) async fn evaluate_planned_deletes_circuit_breaker(
    coord: &SyncCoordinator,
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
        let recent_net_deletes = coord.recent_task_delete_count(&task.id).await?;
        let effective_net_deletes = current_net_deletes.saturating_add(recent_net_deletes);
        let scan_req = SyncCoordinator::circuit_breaker_scan_requirement(
            task.circuit_breaker_enabled,
            task.max_delete_count,
            task.max_delete_ratio,
            effective_net_deletes,
            0,
        );
        let disk_existing_strms = SyncCoordinator::count_existing_strms_for_breaker(
            scan_req,
            recent_net_deletes,
            std::mem::take(&mut plan.strm_roots),
        )
        .await?;
        let total_existing_strms = disk_existing_strms.saturating_add(recent_net_deletes);
        SyncCoordinator::evaluate_circuit_breaker_with_window(
            task.circuit_breaker_enabled,
            task.max_delete_count,
            task.max_delete_ratio,
            current_net_deletes,
            recent_net_deletes,
            super::super::INCREMENTAL_DELETE_WINDOW_MINS,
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
            media_migration_items: Vec::new(),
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
