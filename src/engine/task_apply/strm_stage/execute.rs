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
