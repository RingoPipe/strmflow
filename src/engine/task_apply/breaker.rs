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
                strm_roots.iter().fold(0usize, |acc, r| {
                    acc.saturating_add(count_surviving_main_strms(r))
                })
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
    let planned_strm_deletes: usize = plan
        .pending_folder_deletes
        .iter()
        .fold(plan.pending_strm_deletes.len(), |acc, d| {
            acc.saturating_add(d.est_strm_count)
        });
    let planned_strm_creates = stats.strm_created.saturating_add(verified_planned_creates);
    let current_net_deletes = planned_strm_deletes.saturating_sub(planned_strm_creates);

    let trigger_reason = if dry_run || current_net_deletes == 0 {
        None
    } else {
        if coord.is_shutting_down() {
            anyhow::bail!("任务已取消");
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::task_apply::state::{
        PendingFolderDelete, PendingMetaDelete, PendingStrmDelete,
    };
    use crate::engine::task_apply::test_harness::{make_test_coord, make_test_task};
    use tempfile::TempDir;

    #[test]
    fn dedupe_and_prune_strm_roots_collapses_nested_and_keeps_disjoint_siblings() {
        let tmp = TempDir::new().unwrap();
        let parent = tmp.path().join("media");
        let nested = parent.join("movies");
        let sibling = tmp.path().join("media2");
        std::fs::create_dir_all(&nested).unwrap();
        std::fs::create_dir_all(&sibling).unwrap();

        let pruned = dedupe_and_prune_strm_roots(vec![
            nested.clone(),
            parent.clone(),
            parent.clone(),
            sibling.clone(),
            PathBuf::new(),
        ]);

        assert_eq!(pruned.len(), 2);
        assert!(pruned.contains(&parent));
        assert!(pruned.contains(&sibling));
        assert!(!pruned.contains(&nested));
    }

    #[tokio::test]
    async fn count_existing_strms_for_breaker_handles_not_needed_bounded_and_unbounded() {
        let tmp = TempDir::new().unwrap();
        let root_a = tmp.path().join("a");
        let nested_a = root_a.join("sub");
        let root_b = tmp.path().join("b");
        std::fs::create_dir_all(&nested_a).unwrap();
        std::fs::create_dir_all(&root_b).unwrap();

        for i in 0..3 {
            std::fs::write(root_a.join(format!("a{i}.strm")), "x").unwrap();
        }
        std::fs::write(nested_a.join("n0.strm"), "x").unwrap();
        for i in 0..4 {
            std::fs::write(root_b.join(format!("b{i}.strm")), "x").unwrap();
        }

        let roots = vec![nested_a, root_a, root_b];

        assert_eq!(
            count_existing_strms_for_breaker(
                CircuitBreakerScanRequirement::NotNeeded,
                0,
                roots.clone()
            )
            .await
            .unwrap(),
            0
        );
        // When recent_net_deletes already meets or exceeds the bounded limit, disk_limit == 0.
        assert_eq!(
            count_existing_strms_for_breaker(
                CircuitBreakerScanRequirement::Bounded(5),
                5,
                roots.clone()
            )
            .await
            .unwrap(),
            0
        );
        // Bounded scan stops once disk_limit (limit - recent_net_deletes) is reached.
        assert_eq!(
            count_existing_strms_for_breaker(
                CircuitBreakerScanRequirement::Bounded(6),
                2,
                roots.clone()
            )
            .await
            .unwrap(),
            4
        );
        // Unbounded scan deduplicates overlapping roots so nested_a is not double-counted.
        assert_eq!(
            count_existing_strms_for_breaker(CircuitBreakerScanRequirement::Unbounded, 0, roots)
                .await
                .unwrap(),
            8
        );
    }

    #[tokio::test]
    async fn evaluate_planned_deletes_respects_dry_run_net_zero_and_exact_count_boundary() {
        let tmp = TempDir::new().unwrap();
        let (_db, coord) = make_test_coord(&tmp.path().join("cb_bounds.db"));
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        for i in 0..10 {
            std::fs::write(strm_root.join(format!("keep{i}.strm")), "x").unwrap();
        }

        let mut task = make_test_task("t_cb", "CBTask", "drv_1", &strm_root);
        task.circuit_breaker_enabled = true;
        task.max_delete_count = 2;
        task.max_delete_ratio = 0.99;

        let mk_plan = |count: usize| {
            let mut plan = TaskApplyPlan::default();
            plan.strm_roots.push(strm_root.clone());
            for i in 0..count {
                plan.pending_strm_deletes.push(PendingStrmDelete {
                    local_path: strm_root.join(format!("d{i}.strm")),
                    rel_label: format!("d{i}.strm"),
                    mapping_strm_root: strm_root.clone(),
                    cloud_full_path: format!("/Movies/d{i}.mkv"),
                });
            }
            plan
        };

        // Dry run never trips even above threshold.
        let mut stats = SyncExecutionStats::default();
        let mut plan = mk_plan(5);
        let (batch, log) =
            evaluate_planned_deletes_circuit_breaker(&coord, &task, true, 0, &mut stats, &mut plan)
                .await
                .unwrap();
        assert!(batch.is_none() && log.is_none());
        assert!(!stats.circuit_breaker_triggered);

        // Net-zero deletes (creates offset deletes) never trip.
        let mut stats = SyncExecutionStats::default();
        let mut plan = mk_plan(4);
        let (batch, log) = evaluate_planned_deletes_circuit_breaker(
            &coord, &task, false, 4, &mut stats, &mut plan,
        )
        .await
        .unwrap();
        assert!(batch.is_none() && log.is_none());

        // Exact boundary (net_deletes == max_delete_count) does not trip.
        let mut stats = SyncExecutionStats::default();
        let mut plan = mk_plan(2);
        let (batch, log) = evaluate_planned_deletes_circuit_breaker(
            &coord, &task, false, 0, &mut stats, &mut plan,
        )
        .await
        .unwrap();
        assert!(batch.is_none() && log.is_none());

        // One above boundary (net_deletes == max_delete_count + 1) trips and clears pending deletes.
        let mut stats = SyncExecutionStats::default();
        let mut plan = mk_plan(3);
        let dup_meta = strm_root.join("dup.nfo");
        for _ in 0..2 {
            plan.pending_meta_deletes.push(PendingMetaDelete {
                local_path: dup_meta.clone(),
                rel_label: "dup.nfo".into(),
                error_prefix: "err",
                sample_action: None,
                downstream_event: None,
            });
        }
        let (batch, log) = evaluate_planned_deletes_circuit_breaker(
            &coord, &task, false, 0, &mut stats, &mut plan,
        )
        .await
        .unwrap();
        let batch = batch.expect("expected circuit breaker batch");
        assert!(log.is_some());
        assert!(stats.circuit_breaker_triggered);
        assert_eq!(
            stats.pending_approval_id.as_deref(),
            Some(batch.id.as_str())
        );
        assert_eq!(batch.delete_strm_paths.len(), 3);
        assert_eq!(batch.delete_meta_paths.len(), 1);
        assert!(plan.pending_strm_deletes.is_empty());
        assert!(plan.pending_meta_deletes.is_empty());
        assert_eq!(plan.extra_broadcasts.len(), 1);
        assert_eq!(plan.extra_broadcasts[0].event_kind, "circuit_breaker");

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn evaluate_planned_deletes_trips_on_windowed_history_and_folder_estimates() {
        let tmp = TempDir::new().unwrap();
        let (_db, coord) = make_test_coord(&tmp.path().join("cb_window.db"));
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        for i in 0..10 {
            std::fs::write(strm_root.join(format!("keep{i}.strm")), "x").unwrap();
        }

        let mut task = make_test_task("t_win", "WinTask", "drv_1", &strm_root);
        task.circuit_breaker_enabled = true;
        task.max_delete_count = 3;
        task.max_delete_ratio = 0.99;

        // Record 2 recent deletes in the rolling window so a folder with 2 estimated STRMs trips (> 3).
        coord.record_task_deletes(&task.id, 2).await.unwrap();

        let mut stats = SyncExecutionStats::default();
        let mut plan = TaskApplyPlan::default();
        plan.strm_roots.push(strm_root.clone());
        plan.pending_folder_deletes.push(PendingFolderDelete {
            local_path: strm_root.join("Show"),
            rel_label: "Show".into(),
            est_strm_count: 2,
            mapping_strm_root: strm_root.clone(),
            cloud_full_path: "/Movies/Show".into(),
        });

        let (batch, log) = evaluate_planned_deletes_circuit_breaker(
            &coord, &task, false, 0, &mut stats, &mut plan,
        )
        .await
        .unwrap();
        let batch = batch.expect("windowed history + folder estimate should trip breaker");
        assert!(log.is_some());
        assert_eq!(batch.delete_folder_paths.len(), 1);
        assert!(plan.pending_folder_deletes.is_empty());

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn evaluate_planned_deletes_trips_on_ratio_limit_and_skips_when_disabled() {
        let tmp = TempDir::new().unwrap();
        let (_db, coord) = make_test_coord(&tmp.path().join("cb_ratio.db"));
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        for i in 0..100 {
            std::fs::write(strm_root.join(format!("item{i}.strm")), "x").unwrap();
        }

        let mut task = make_test_task("t_ratio", "RatioTask", "drv_1", &strm_root);
        task.circuit_breaker_enabled = true;
        task.max_delete_count = 100;
        task.max_delete_ratio = 0.25;

        let mk_plan = || {
            let mut plan = TaskApplyPlan::default();
            plan.strm_roots.push(strm_root.clone());
            for i in 0..51 {
                plan.pending_strm_deletes.push(PendingStrmDelete {
                    local_path: strm_root.join(format!("item{i}.strm")),
                    rel_label: format!("item{i}.strm"),
                    mapping_strm_root: strm_root.clone(),
                    cloud_full_path: format!("/Movies/item{i}.mkv"),
                });
            }
            plan
        };

        // 51 of 100 surviving STRMs (51%) exceeds max_delete_ratio (25%) while below count limit.
        let mut stats = SyncExecutionStats::default();
        let mut plan = mk_plan();
        let (batch, log) = evaluate_planned_deletes_circuit_breaker(
            &coord, &task, false, 0, &mut stats, &mut plan,
        )
        .await
        .unwrap();
        assert!(batch.is_some());
        assert_eq!(log.map(|(r, _)| r), Some(CircuitBreakerReason::Ratio));

        // Disabled breaker never trips even at 51%.
        task.circuit_breaker_enabled = false;
        let mut stats = SyncExecutionStats::default();
        let mut plan = mk_plan();
        let (batch, log) = evaluate_planned_deletes_circuit_breaker(
            &coord, &task, false, 0, &mut stats, &mut plan,
        )
        .await
        .unwrap();
        assert!(batch.is_none() && log.is_none());

        coord.shutdown_log_writer().await;
    }

    #[tokio::test]
    async fn evaluate_planned_deletes_handles_overflow_non_finite_ratio_and_shutdown() {
        let tmp = TempDir::new().unwrap();
        let (_db, coord, shutdown_tx) = super::super::test_harness::make_test_coord_with_shutdown(
            &tmp.path().join("cb_edge.db"),
        );
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        for i in 0..25 {
            std::fs::write(strm_root.join(format!("item{i}.strm")), "x").unwrap();
        }

        let mut task = make_test_task("t_edge", "EdgeTask", "drv_1", &strm_root);
        task.circuit_breaker_enabled = true;
        task.max_delete_count = 10;
        task.max_delete_ratio = f64::NAN;

        // Saturating fold must not panic when est_strm_count overflows usize::MAX.
        let mut stats = SyncExecutionStats::default();
        let mut plan = TaskApplyPlan::default();
        plan.strm_roots.push(strm_root.clone());
        plan.pending_folder_deletes.push(PendingFolderDelete {
            local_path: strm_root.join("BigA"),
            rel_label: "BigA".into(),
            est_strm_count: usize::MAX,
            mapping_strm_root: strm_root.clone(),
            cloud_full_path: "/Movies/BigA".into(),
        });
        plan.pending_folder_deletes.push(PendingFolderDelete {
            local_path: strm_root.join("BigB"),
            rel_label: "BigB".into(),
            est_strm_count: 5,
            mapping_strm_root: strm_root.clone(),
            cloud_full_path: "/Movies/BigB".into(),
        });

        let (batch, log) = evaluate_planned_deletes_circuit_breaker(
            &coord, &task, false, 0, &mut stats, &mut plan,
        )
        .await
        .unwrap();
        assert!(batch.is_some());
        assert!(log.is_some());
        assert!(stats.circuit_breaker_triggered);

        // Shutdown must abort breaker evaluation before DB/disk work.
        let _ = shutdown_tx.send(true);
        let mut sd_stats = SyncExecutionStats::default();
        let mut sd_plan = TaskApplyPlan::default();
        sd_plan.strm_roots.push(strm_root.clone());
        sd_plan.pending_strm_deletes.push(PendingStrmDelete {
            local_path: strm_root.join("item0.strm"),
            rel_label: "item0.strm".into(),
            mapping_strm_root: strm_root,
            cloud_full_path: "/Movies/item0.mkv".into(),
        });
        let err = evaluate_planned_deletes_circuit_breaker(
            &coord,
            &task,
            false,
            0,
            &mut sd_stats,
            &mut sd_plan,
        )
        .await
        .expect_err("shutdown must cancel breaker evaluation");
        assert!(err.to_string().contains("任务已取消"));

        coord.shutdown_log_writer().await;
    }
}
