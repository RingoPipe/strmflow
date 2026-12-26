use crate::engine::helpers::{is_pure_attribute_touch, should_use_sync_rclone_barrier};
use crate::engine::incremental::IncrementalRunCtx;
use crate::engine::locks::sleep_cancellable;
use crate::engine::overlay::ResolvedCloudChange;
use crate::engine::SyncCoordinator;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::AppConfig;
use anyhow::{bail, Result};
use std::time::Duration;

pub(in crate::engine::incremental) fn collect_refresh_hints(
    resolved_changes: &[ResolvedCloudChange],
) -> (Vec<RcloneRefreshHint>, Vec<(String, bool)>) {
    let mut rclone_hints: Vec<RcloneRefreshHint> = Vec::new();
    let mut alist_refresh_paths: Vec<(String, bool)> = Vec::new();
    for rc in resolved_changes {
        // Skip pure permission/attribute touches (same path, unchanged MD5/size, or untouched dir)
        // so bulk permission storms never flood Rclone/Alist or trigger root recursive refreshes.
        if is_pure_attribute_touch(
            rc.is_dir,
            rc.old_path.as_deref(),
            rc.new_path.as_deref(),
            &rc.old_md5,
            rc.old_size,
            rc.new_node.as_ref(),
        ) {
            continue;
        }
        if let Some(ref op) = rc.old_path {
            rclone_hints.push(RcloneRefreshHint {
                path: op.clone(),
                is_dir: rc.is_dir,
                is_deleted: true,
            });
            alist_refresh_paths.push((op.clone(), rc.is_dir));
        }
        if let Some(ref np) = rc.new_path {
            rclone_hints.push(RcloneRefreshHint {
                path: np.clone(),
                is_dir: rc.is_dir,
                is_deleted: false,
            });
            alist_refresh_paths.push((np.clone(), rc.is_dir));
        }
    }
    (rclone_hints, alist_refresh_paths)
}

pub(in crate::engine::incremental) async fn maybe_run_sync_rclone_barrier(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    base_token: &str,
    rclone_hints: &[RcloneRefreshHint],
    alist_refresh_paths: &[(String, bool)],
) -> Result<Option<bool>> {
    if ctx.dry_run || rclone_hints.is_empty() {
        return Ok(Some(false));
    }
    // Consecutive deferred retries replay the same `base_token` delta window; skip
    // redundant Rclone/Alist refreshes that already ran on the initial attempt.
    if coord.consecutive_token_deferral_count(ctx.drive_id, base_token) >= 1 {
        return Ok(Some(false));
    }
    if !should_use_sync_rclone_barrier(ctx.tasks, ctx.cfg) {
        return Ok(Some(true));
    }
    // Run Rclone barrier wait + Alist refresh OUTSIDE `drive_locks` while ensuring
    // Rclone barrier completes BEFORE local-mount tasks read from mount.
    dispatch_rclone_and_alist_refresh(
        coord,
        ctx.cfg,
        rclone_hints,
        alist_refresh_paths,
        true,
        ctx.ctrl_ref(),
    )
    .await?;
    let cur_token = coord
        .db
        .get_drive(ctx.drive_id)
        .await?
        .map_or_default(|d| d.start_page_token);
    if cur_token != base_token {
        return Ok(None);
    }
    Ok(Some(false))
}

pub(in crate::engine::incremental) async fn dispatch_rclone_and_alist_refresh(
    coord: &SyncCoordinator,
    cfg: &AppConfig,
    rclone_hints: &[RcloneRefreshHint],
    alist_refresh_paths: &[(String, bool)],
    sync_barrier: bool,
    ctrl: Option<&JobControl>,
) -> Result<()> {
    if ctrl.is_some_and(JobControl::is_cancelled) {
        bail!("任务已取消");
    }
    let rclone_fut = async {
        let rc_report = coord
            .dispatcher
            .notify_rclone_report_with_control(
                &cfg.rclone_shared_mappings,
                &cfg.rclone_targets,
                rclone_hints,
                sync_barrier,
                ctrl,
            )
            .await;
        let did_rclone = !rc_report.is_empty();
        for (is_failure, msg) in rc_report.into_classified_logs() {
            let level = if is_failure { "WARN" } else { "INFO" };
            coord.emit_log(level, "Rclone", msg);
        }
        if sync_barrier && did_rclone && cfg.server.rclone_wait_seconds > 0 {
            sleep_cancellable(
                Duration::from_secs(cfg.server.rclone_wait_seconds.min(120)),
                ctrl,
            )
            .await?;
        }
        Ok::<(), anyhow::Error>(())
    };
    let alist_fut = async {
        let alist_report = coord
            .dispatcher
            .notify_alist_report_with_control(&cfg.alist_targets, alist_refresh_paths, ctrl)
            .await;
        for (is_failure, msg) in alist_report.into_classified_logs() {
            let level = if is_failure { "WARN" } else { "INFO" };
            coord.emit_log(level, "Alist", msg);
        }
    };
    if let Some(c) = ctrl {
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            (rclone_res, ()) = async { tokio::join!(rclone_fut, alist_fut) } => {
                rclone_res?;
            }
        }
    } else {
        let (rclone_res, ()) = tokio::join!(rclone_fut, alist_fut);
        rclone_res?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::collect_refresh_hints;
    use crate::engine::overlay::ResolvedCloudChange;
    use crate::models::CloudNode;

    fn node(id: &str, md5: &str, size: i64, is_dir: bool) -> CloudNode {
        CloudNode {
            id: id.to_string(),
            drive_id: "d1".to_string(),
            parent_id: "p1".to_string(),
            name: "item".to_string(),
            mime_type: String::new(),
            is_dir,
            size,
            md5_checksum: md5.to_string(),
            modified_time: 0,
            shortcut_target_id: String::new(),
            shortcut_target_mime: String::new(),
            trashed: false,
        }
    }

    #[test]
    fn collect_refresh_hints_skips_pure_attribute_touches_and_tracks_moves_creates_deletes() {
        let changes = vec![
            // Pure attribute touch (same path, same md5 & size) -> skipped.
            ResolvedCloudChange {
                file_id: "f_touch".to_string(),
                is_dir: false,
                old_path: Some("/Drive/a.mkv".to_string()),
                new_path: Some("/Drive/a.mkv".to_string()),
                old_parent_id: "p1".to_string(),
                old_name: "a.mkv".to_string(),
                old_md5: "abc".to_string(),
                old_size: 100,
                new_node: Some(node("f_touch", "abc", 100, false)),
                deleted_subtree_files: 0,
            },
            // Rename/move -> emits both deleted old_path and alive new_path.
            ResolvedCloudChange {
                file_id: "f_move".to_string(),
                is_dir: false,
                old_path: Some("/Drive/old.mkv".to_string()),
                new_path: Some("/Drive/new.mkv".to_string()),
                old_parent_id: "p1".to_string(),
                old_name: "old.mkv".to_string(),
                old_md5: "abc".to_string(),
                old_size: 100,
                new_node: Some(node("f_move", "abc", 100, false)),
                deleted_subtree_files: 0,
            },
            // Pure delete -> emits deleted hint only.
            ResolvedCloudChange {
                file_id: "d_del".to_string(),
                is_dir: true,
                old_path: Some("/Drive/DeletedDir".to_string()),
                new_path: None,
                old_parent_id: "p1".to_string(),
                old_name: "DeletedDir".to_string(),
                old_md5: String::new(),
                old_size: 0,
                new_node: None,
                deleted_subtree_files: 3,
            },
        ];

        let (rclone_hints, alist_paths) = collect_refresh_hints(&changes);
        assert_eq!(rclone_hints.len(), 3);
        assert_eq!(rclone_hints[0].path, "/Drive/old.mkv");
        assert!(rclone_hints[0].is_deleted);
        assert_eq!(rclone_hints[1].path, "/Drive/new.mkv");
        assert!(!rclone_hints[1].is_deleted);
        assert_eq!(rclone_hints[2].path, "/Drive/DeletedDir");
        assert!(rclone_hints[2].is_dir);
        assert!(rclone_hints[2].is_deleted);
        assert_eq!(
            alist_paths,
            vec![
                ("/Drive/old.mkv".to_string(), false),
                ("/Drive/new.mkv".to_string(), false),
                ("/Drive/DeletedDir".to_string(), true),
            ]
        );
    }
}
