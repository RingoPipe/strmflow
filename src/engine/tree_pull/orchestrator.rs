use super::super::locks::lock_mutex_cancellable;
use super::super::SyncCoordinator;
use super::{two_phase, window_reconcile};
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};

pub(super) async fn spawn_pull_drive_full_tree_ex(
    coord: &SyncCoordinator,
    drive_id: &str,
    continue_calibrate: bool,
) -> Result<bool> {
    let action_label = if continue_calibrate {
        "全量拉取目录树（续探）"
    } else {
        "全量拉取目录树"
    };
    let init_phase = "正在准备从 Google Drive 拉取节点列表...";
    let Some(job_guard) =
        coord.try_begin_unique_job("tree_pull", drive_id, drive_id, action_label, init_phase)
    else {
        return Ok(false);
    };
    let drive = coord
        .db
        .get_drive(drive_id)
        .await?
        .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id))?;
    coord.update_job_metadata(job_guard.id(), &drive.drive_name, init_phase);
    let coord_bg = coord.clone();
    let did = drive.drive_id.clone();
    Ok(coord.spawn_background_task(async move {
        let _guard = job_guard;
        let jid = _guard.id().to_string();
        if let Err(e) =
            pull_drive_full_tree_with_job(&coord_bg, &did, Some(&jid), continue_calibrate, None)
                .await
        {
            coord_bg.emit_log(
                "ERROR",
                "TreeSync",
                format!("拉取目录树失败 ({}): {}", did, e),
            );
        }
    }))
}

pub(super) async fn pull_drive_full_tree_with_job(
    coord: &SyncCoordinator,
    drive_id: &str,
    existing_job_id: Option<&str>,
    continue_calibrate: bool,
    parent_ctrl: Option<&JobControl>,
) -> Result<DriveRecord> {
    let job_ctrl = existing_job_id.and_then(|jid| coord.get_job_control(jid));
    if let (Some(p), Some(ctrl)) = (parent_ctrl, job_ctrl.as_ref()) {
        p.link_child(ctrl);
    }
    let effective_ctrl = job_ctrl.as_deref().or(parent_ctrl);

    let maint_lock = coord.maintenance_lock_for_drive(drive_id);
    let _maint_guard = lock_mutex_cancellable(&maint_lock, effective_ctrl).await?;

    let drive = coord
        .db
        .get_drive(drive_id)
        .await?
        .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id))?;
    let had_prior_token = drive
        .provider_type
        .capabilities()
        .supports_incremental_cursor
        && !drive.start_page_token.trim().is_empty();

    let Some(outcome) = two_phase::pull_drive_full_tree_two_phase_with_control(
        coord,
        drive_id,
        existing_job_id,
        continue_calibrate,
        had_prior_token,
        true,
        effective_ctrl,
    )
    .await?
    else {
        return Ok(drive);
    };
    if effective_ctrl.is_some_and(|c| c.is_cancelled()) {
        bail!("任务已取消");
    }

    let fallback_drive = outcome.drive.clone();
    let pending_downstream = window_reconcile::reconcile_post_pull_window(
        coord,
        drive_id,
        had_prior_token,
        outcome,
        effective_ctrl,
    )
    .await?;

    drop(_maint_guard);

    // Dispatch downstream Emby, webhook, and broadcast notifications OUTSIDE `drive_locks`.
    if !pending_downstream.is_empty() {
        coord.dispatch_pending_downstream(pending_downstream).await;
    }

    Ok(coord
        .db
        .get_drive(drive_id)
        .await?
        .unwrap_or(fallback_drive))
}
