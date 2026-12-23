use super::plan::DownloadConcurrencyPlan;
use super::types::MetaDownloadBatchOutcome;
use crate::engine::full_sync::meta_stage::{StagedMetaDownloadBatch, StagedMoveOutcome};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use crate::metadata_transfer::MetaDownloadOutcome;
use crate::models::DownstreamChangeEvent;
use anyhow::Result;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) struct StagedMoveResultRow {
    pub(super) orig_idx: usize,
    pub(super) rel_path: String,
    pub(super) final_dst: PathBuf,
    pub(super) event: DownstreamChangeEvent,
    pub(super) res: Result<StagedMoveOutcome>,
}

pub(super) fn empty_batch_outcome() -> MetaDownloadBatchOutcome {
    MetaDownloadBatchOutcome {
        was_cancelled: false,
        downloaded: 0,
        events: Vec::new(),
        errors: Vec::new(),
    }
}

pub(super) fn report_initial_download_progress(
    coord: &SyncCoordinator,
    job_id: Option<&str>,
    plan: &DownloadConcurrencyPlan,
) {
    if let Some(jid) = job_id {
        coord.update_job_progress(
            jid,
            format!(
                "正在拉取元数据 0/{}（{} {} 流 · 载体 {} 号）",
                plan.unique_count, plan.mode_tag, plan.dl_conc, plan.acct_count
            ),
            0,
            Some(plan.unique_count),
        );
    }
}

pub(super) type ProgressCallback = Arc<dyn Fn(usize, usize, usize) + Send + Sync>;
pub(super) type RateLimitCallback = Arc<dyn Fn(usize, usize) + Send + Sync>;

pub(super) fn build_progress_callback(
    coord: &SyncCoordinator,
    job_id: Option<&str>,
    plan: &DownloadConcurrencyPlan,
) -> Option<ProgressCallback> {
    let mode_tag = plan.mode_tag;
    let acct_n = plan.acct_count;
    job_id.map(|jid| {
        let coord_p = coord.clone();
        let jid_owned = jid.to_string();
        Arc::new(move |done: usize, total: usize, cur_c: usize| {
            if done.is_multiple_of(10) || done == total {
                coord_p.update_job_progress(
                    &jid_owned,
                    format!(
                        "正在并发拉取元数据 {}/{}（{} {} 并发 · {} 账号）",
                        done, total, mode_tag, cur_c, acct_n
                    ),
                    done,
                    Some(total),
                );
            }
        }) as ProgressCallback
    })
}

pub(super) fn build_rate_limit_callback(coord: &SyncCoordinator) -> RateLimitCallback {
    let coord_rl = coord.clone();
    Arc::new(move |prev, next| {
        coord_rl.emit_log(
            "WARN",
            "SyncMeta",
            format!(
                "元数据并发拉取检测到连续 429 限流，本轮自动降速：{} → {} 并发",
                prev, next
            ),
        );
    })
}

pub(super) fn map_pipeline_outcome(outcome: MetaDownloadOutcome) -> MetaDownloadBatchOutcome {
    MetaDownloadBatchOutcome {
        was_cancelled: outcome.was_cancelled,
        downloaded: outcome.downloaded,
        events: outcome.events,
        errors: outcome
            .errors
            .into_iter()
            .map(|(rel, err)| format!("{}: {}", rel, err))
            .collect(),
    }
}

pub(super) fn apply_move_results(
    results: Vec<StagedMoveResultRow>,
    move_ctrl: Option<&JobControl>,
    moved_count: &mut usize,
    final_events: &mut [Option<DownstreamChangeEvent>],
    was_cancelled: &mut bool,
    errors: &mut Vec<String>,
) {
    for row in results {
        match row.res {
            Ok(StagedMoveOutcome::Moved) => {
                *moved_count += 1;
                final_events[row.orig_idx] = Some(row.event);
            }
            Ok(StagedMoveOutcome::SkippedDeletedParent) => {
                tracing::info!(
                    dst = %row.final_dst.display(),
                    rel_path = %row.rel_path,
                    "Skipped committing staged metadata because target parent directory was deleted concurrently"
                );
            }
            Err(e) => {
                if move_ctrl.is_some_and(|c| c.is_cancelled()) {
                    *was_cancelled = true;
                } else {
                    errors.push(format!("{}: {}", row.rel_path, e));
                }
            }
        }
    }
}

pub(super) async fn cleanup_aborted_stage_batch(
    mut batch: StagedMetaDownloadBatch,
    was_cancelled: bool,
) -> MetaDownloadBatchOutcome {
    let orig_len = batch.orig_len;
    let errors = std::mem::take(&mut batch.errors);
    batch.cleanup_async().await;
    MetaDownloadBatchOutcome {
        was_cancelled,
        downloaded: 0,
        events: vec![None; orig_len],
        errors,
    }
}
