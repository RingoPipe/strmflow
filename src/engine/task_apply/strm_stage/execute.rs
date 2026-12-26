use super::super::state::{CandidateEventSlot, PrevalidatedStrmCreates, TaskApplyPlan};
use super::slots::record_strm_write_outcome;
use crate::models::{DownstreamChangeEvent, SyncExecutionStats};
use crate::strm::{build_strm_content, write_strm_if_changed_async};
use anyhow::{anyhow, Result};

pub(in super::super) async fn execute_strm_create_candidates(
    dry_run: bool,
    stats: &mut SyncExecutionStats,
    plan: &mut TaskApplyPlan,
    mut prevalidated_strms: PrevalidatedStrmCreates,
) -> Result<Vec<Option<DownstreamChangeEvent>>> {
    let candidates = std::mem::take(&mut plan.create_candidates);
    let mut strm_events: Vec<Option<DownstreamChangeEvent>> =
        vec![None; prevalidated_strms.validated_strm_paths.len()];

    for (cand, strm_slot) in candidates
        .into_iter()
        .zip(prevalidated_strms.strm_slot_by_cand)
    {
        let Some(idx) = strm_slot else {
            continue;
        };
        let strm_res = prevalidated_strms
            .validated_strm_paths
            .get_mut(idx)
            .and_then(Option::take)
            .unwrap_or_else(|| Err(anyhow!("缺少批量 STRM 路径校验结果")));
        let strm_path = match strm_res {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!(
                    rel = %cand.rel_path,
                    error = %e,
                    "Skipping unsafe STRM path in incremental sync"
                );
                stats.errors.push(format!("{}: {}", cand.rel_path, e));
                continue;
            }
        };
        let link = build_strm_content(&cand.scoped_task, &cand.full_cloud_path, &cand.rel_path);
        let outcome = match write_strm_if_changed_async(
            strm_path.clone(),
            link,
            cand.scoped_task.force_overwrite_strm,
            dry_run,
        )
        .await
        {
            Ok(outcome) => outcome,
            Err(e) => {
                stats
                    .errors
                    .push(format!("写入本地 STRM 失败 {}: {}", cand.rel_path, e));
                continue;
            }
        };
        let mut single = Vec::new();
        record_strm_write_outcome(
            outcome,
            cand.full_cloud_path,
            cand.rel_path,
            strm_path,
            cand.node.size,
            stats,
            &mut single,
        );
        if let Some(CandidateEventSlot::Ready(ev)) = single.into_iter().next() {
            if let Some(slot) = strm_events.get_mut(idx) {
                *slot = Some(ev);
            }
        }
    }

    Ok(strm_events)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::task_apply::state::CreateCandidate;
    use crate::engine::task_apply::test_harness::{make_test_node, make_test_task};
    use tempfile::TempDir;

    #[tokio::test]
    async fn execute_strm_create_candidates_handles_errors_missing_slots_and_success() {
        let tmp = TempDir::new().unwrap();
        let strm_root = tmp.path().join("strm");
        std::fs::create_dir_all(&strm_root).unwrap();
        // Obstruction directory at target .strm path forces a write error.
        let obstructed_strm = strm_root.join("Blocked.strm");
        std::fs::create_dir(&obstructed_strm).unwrap();
        let good_strm = strm_root.join("Good.strm");

        let task = make_test_task("t1", "T1", "drv1", &strm_root);
        let mk_cand = |rel: &str, name: &str| CreateCandidate {
            node: make_test_node("n", "drv1", "p", name, false, 1024, ""),
            full_cloud_path: format!("/Movies/{rel}"),
            rel_path: rel.into(),
            mapping_strm_root: strm_root.clone(),
            scoped_task: task.clone(),
        };

        let mut plan = TaskApplyPlan {
            create_candidates: vec![
                mk_cand("Ignored.nfo", "Ignored.nfo"),
                mk_cand("../Unsafe.mkv", "Unsafe.mkv"),
                mk_cand("MissingSlot.mkv", "MissingSlot.mkv"),
                mk_cand("Blocked.mkv", "Blocked.mkv"),
                mk_cand("Good.mkv", "Good.mkv"),
            ],
            ..Default::default()
        };

        let prevalidated = PrevalidatedStrmCreates {
            verified_planned_creates: 2,
            strm_slot_by_cand: vec![None, Some(0), Some(1), Some(2), Some(3)],
            validated_strm_paths: vec![
                Some(Err(anyhow!("path traversal"))),
                None,
                Some(Ok(obstructed_strm)),
                Some(Ok(good_strm.clone())),
            ],
        };

        let mut stats = SyncExecutionStats::default();
        let events = execute_strm_create_candidates(false, &mut stats, &mut plan, prevalidated)
            .await
            .unwrap();

        assert!(plan.create_candidates.is_empty());
        assert_eq!(stats.strm_created, 1);
        assert_eq!(stats.errors.len(), 3);
        assert!(stats.errors[0].contains("../Unsafe.mkv"));
        assert!(stats.errors[1].contains("缺少批量 STRM 路径校验结果"));
        assert!(stats.errors[2].contains("写入本地 STRM 失败 Blocked.mkv"));
        assert!(events[0].is_none());
        assert!(events[1].is_none());
        assert!(events[2].is_none());
        assert!(events[3].is_some());
        assert!(good_strm.exists());
    }
}
