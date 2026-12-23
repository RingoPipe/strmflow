use super::super::super::MAX_SAMPLE_ACTIONS;
use super::super::state::FullSyncRunState;
use crate::models::PendingApprovalBatch;
use anyhow::{anyhow, Result};
use std::path::PathBuf;

pub(super) async fn delete_or_defer_local_only_metas(
    dry_run: bool,
    local_metas_to_delete: Vec<(PathBuf, String)>,
    pending_approval: &mut Option<(PendingApprovalBatch, crate::engine::CircuitBreakerReason)>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    if local_metas_to_delete.is_empty() {
        return Ok(());
    }
    if state.stats.circuit_breaker_triggered {
        if let Some((ref mut batch, _)) = pending_approval {
            batch.delete_meta_paths.extend(
                local_metas_to_delete
                    .into_iter()
                    .map(|(lp, _)| lp.to_string_lossy().to_string()),
            );
        }
        return Ok(());
    }

    let sample_room = MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len());
    let (deleted_cnt, samples) = tokio::task::spawn_blocking(move || {
        let mut cnt = 0usize;
        let mut samples = Vec::new();
        for (lp, rel_s) in local_metas_to_delete {
            if !dry_run {
                let _ = std::fs::remove_file(&lp);
            }
            cnt += 1;
            if samples.len() < sample_room {
                samples.push(format!("[-多余元数据] {}", rel_s));
            }
        }
        (cnt, samples)
    })
    .await
    .map_err(|e| anyhow!("清理多余元数据任务异常: {}", e))?;
    state.stats.meta_deleted_or_gc += deleted_cnt;
    state.stats.sample_actions.extend(samples);
    Ok(())
}
