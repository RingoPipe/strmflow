use super::super::state::{FullLocalScanOutcome, FullSyncRunCtx, FullSyncRunState, LocalScanCtx};
use super::walk::scan_full_local_blocking;
use crate::engine::{SyncCoordinator, MAX_SAMPLE_ACTIONS};
use crate::models::SyncTask;
use anyhow::{anyhow, bail, Result};
use std::path::{Path, PathBuf};

pub(in super::super) async fn run_full_local_mapping_scan(
    coord: &SyncCoordinator,
    task: &SyncTask,
    scoped_task: &SyncTask,
    m_strm_root: &Path,
    ctx: &FullSyncRunCtx<'_>,
    state: &mut FullSyncRunState,
) -> Result<()> {
    let mount_root_str = scoped_task.local_mount_root.trim().to_string();
    if mount_root_str.is_empty() {
        bail!(
            "本地扫描模式要求有效的挂载源目录，当前 '{}' 不存在",
            scoped_task.local_mount_root
        );
    }
    let mount_root = PathBuf::from(&mount_root_str);
    coord.update_job_progress(
        ctx.task_job_id,
        format!("正在扫描本地目录 {}...", mount_root.display()),
        state.scanned_entries_total,
        None,
    );

    let scan_ctx = LocalScanCtx {
        coord: coord.clone(),
        ctrl: ctx.task_ctrl.clone(),
        job_id: ctx.task_job_id.to_string(),
        task_name: task.name.clone(),
        scoped_task: scoped_task.clone(),
        mount_root,
        m_strm_root: m_strm_root.to_path_buf(),
        rules: ctx.rules.clone(),
        dry_run: ctx.dry_run,
        skip_empty_history: ctx.skip_empty_history,
        cur_scanned: state.scanned_entries_total,
        cur_last_report: state.last_progress_report,
        base_strm_created: state.stats.strm_created,
        sample_room: MAX_SAMPLE_ACTIONS.saturating_sub(state.stats.sample_actions.len()),
    };

    let scan_res = tokio::task::spawn_blocking(move || scan_full_local_blocking(scan_ctx))
        .await
        .map_err(|e| anyhow!("本地扫描任务异常: {}", e))??;

    merge_local_scan_outcome(state, scan_res);
    Ok(())
}

fn merge_local_scan_outcome(state: &mut FullSyncRunState, scan_res: FullLocalScanOutcome) {
    state.was_cancelled = scan_res.was_cancelled;
    state.scanned_entries_total = scan_res.scanned_entries_total;
    state.last_progress_report = scan_res.last_progress_report;
    state.stats.strm_created += scan_res.strm_created;
    state.stats.strm_updated += scan_res.strm_updated;
    state.stats.meta_downloaded += scan_res.meta_downloaded;
    state.stats.meta_oversize_skipped += scan_res.meta_oversize_skipped;
    let oversize_room = 200usize.saturating_sub(state.stats.oversized_meta_items.len());
    state.stats.oversized_meta_items.extend(
        scan_res
            .oversized_meta_items
            .into_iter()
            .take(oversize_room),
    );
    let pending_room = 200usize.saturating_sub(state.pending_oversized_meta.len());
    state.pending_oversized_meta.extend(
        scan_res
            .pending_oversized_meta
            .into_iter()
            .take(pending_room),
    );
    state.stats.sample_actions.extend(scan_res.sample_actions);
    state.stats.errors.extend(scan_res.errors);
    state.downstream_events.extend(scan_res.downstream_events);
    state
        .expected_strm_paths
        .extend_from(scan_res.expected_strm_paths);
    state
        .expected_meta_paths
        .extend_from(scan_res.expected_meta_paths);
}
