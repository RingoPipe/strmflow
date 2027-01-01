use super::helpers::{
    fetch_window_changes_cancellable, load_drive_and_account, load_drive_and_watch_account,
    log_tree_pull_cancelled, replace_drive_tree_and_checkpoint, WindowFetchParams,
};
use super::window_commit::{
    commit_concurrent_window_locked, commit_tree_pull_window_locked, ConcurrentWindowCommitParams,
};
use crate::engine::locks::{lock_mutex_cancellable, lock_mutex_owned_cancellable};
use crate::engine::tree_pull::{fetch, TreeRebuildOutcome};
use crate::engine::SyncCoordinator;
use crate::job_control::JobControl;
use anyhow::{anyhow, Result};
use std::time::Instant;

/// Two-phase lockless full-tree pull.
/// Caller MUST NOT hold `coord.lock_for_drive(drive_id)`.
/// First fetches Google Drive listing pages without holding `drive_locks`, then fetches
/// `[token_before -> T_win]` window changes without holding `drive_locks` BEFORE mutating
/// SQLite (so concurrent incremental syncs never observe a half-replaced tree), and finally
/// acquires `drive_locks` ONCE (zero network I/O) to atomically commit `replace_drive_tree`
/// and stage/commit window changes without ever regressing `start_page_token` backwards.
pub(in crate::engine::tree_pull) async fn pull_drive_full_tree_two_phase_with_control(
    coord: &SyncCoordinator,
    drive_id: &str,
    existing_job_id: Option<&str>,
    continue_calibrate: bool,
    defer_window_token: bool,
    maintenance_lock_held: bool,
    parent_ctrl: Option<&JobControl>,
) -> Result<Option<TreeRebuildOutcome>> {
    let pre_job_ctrl = existing_job_id.and_then(|jid| coord.get_job_control(jid));
    if let (Some(p), Some(ctrl)) = (parent_ctrl, pre_job_ctrl.as_ref()) {
        p.link_child(ctrl);
    }
    let pre_effective_ctrl = pre_job_ctrl.as_deref().or(parent_ctrl);

    let _maint_guard = if maintenance_lock_held {
        None
    } else {
        let maint_lock = coord.maintenance_lock_for_drive(drive_id);
        Some(lock_mutex_owned_cancellable(maint_lock, pre_effective_ctrl).await?)
    };

    let (drive, acc) = load_drive_and_account(coord, drive_id).await?;
    let initial_db_token = drive.start_page_token.clone();
    let supports_incremental_cursor = drive
        .provider_type
        .capabilities()
        .supports_incremental_cursor;

    let t0 = Instant::now();
    let Some((token_before, nodes, job_id, _owned_guard)) =
        fetch::fetch_drive_tree_pages_controlled(
            coord,
            &drive,
            acc.as_ref(),
            existing_job_id,
            continue_calibrate,
            parent_ctrl,
        )
        .await?
    else {
        return Ok(None);
    };

    let lock = coord.lock_for_drive(drive_id);

    if !supports_incremental_cursor {
        let job_ctrl = coord.get_job_control(&job_id);
        let active_ctrl = job_ctrl.as_deref().or(parent_ctrl);
        if active_ctrl.is_some_and(|c| c.is_cancelled()) {
            log_tree_pull_cancelled(coord, &drive.drive_name);
            return Ok(None);
        }
        let _guard = lock_mutex_cancellable(&lock, active_ctrl).await?;
        if active_ctrl.is_some_and(|c| c.is_cancelled()) {
            log_tree_pull_cancelled(coord, &drive.drive_name);
            return Ok(None);
        }
        let latest_drive = coord
            .db
            .get_drive(drive_id)
            .await?
            .ok_or_else(|| anyhow!("全量拉取期间网盘 '{}' 已被删除", drive_id))?;
        let node_count = nodes.len();
        let progress_msg = format!("正在写入 SQLite ({} 节点)...", node_count);
        replace_drive_tree_and_checkpoint(
            coord,
            &job_id,
            progress_msg,
            latest_drive.clone(),
            nodes,
        )
        .await?;
        let updated_drive = coord.db.get_drive(drive_id).await?.unwrap_or(latest_drive);
        coord.emit_log(
            "INFO",
            "TreeSync",
            format!(
                "网盘 '{}' 目录树拉取完成，共 {} 条节点（耗时 {:.1}s）",
                updated_drive.drive_name,
                node_count,
                t0.elapsed().as_secs_f64()
            ),
        );
        return Ok(Some(TreeRebuildOutcome {
            drive: updated_drive,
            token_before: String::new(),
            window_change_count: 0,
            needs_reconcile: false,
            rclone_hints: Vec::new(),
            changed_paths: Vec::new(),
            has_unresolved_delete: false,
            pending_window_token: None,
            deferred_window_changes: Vec::new(),
        }));
    }

    const MAX_WINDOW_ATTEMPTS: usize = 3;
    let mut attempt = 0usize;
    loop {
        let job_ctrl = coord.get_job_control(&job_id);
        let active_ctrl = job_ctrl.as_deref().or(parent_ctrl);
        if active_ctrl.is_some_and(|c| c.is_cancelled()) {
            log_tree_pull_cancelled(coord, &drive.drive_name);
            return Ok(None);
        }

        let (cur_drive_pre, watch_acc) = load_drive_and_watch_account(coord, drive_id).await?;
        let token_before_1b = cur_drive_pre.start_page_token.clone();

        let Some(window_fetch_res) = fetch_window_changes_cancellable(
            coord,
            WindowFetchParams {
                job_id: &job_id,
                node_count: nodes.len(),
                drive: &cur_drive_pre,
                watch_acc: &watch_acc,
                token_before: &token_before,
            },
            active_ctrl,
        )
        .await
        else {
            log_tree_pull_cancelled(coord, &drive.drive_name);
            return Ok(None);
        };

        let _guard = lock_mutex_cancellable(&lock, active_ctrl).await?;
        if active_ctrl.is_some_and(|c| c.is_cancelled()) {
            log_tree_pull_cancelled(coord, &drive.drive_name);
            return Ok(None);
        }

        let latest_drive = coord
            .db
            .get_drive(drive_id)
            .await?
            .ok_or_else(|| anyhow!("全量拉取期间网盘 '{}' 已被删除", drive_id))?;

        let changed_during_1b = latest_drive.start_page_token != token_before_1b;
        if changed_during_1b && attempt + 1 < MAX_WINDOW_ATTEMPTS {
            attempt += 1;
            drop(_guard);
            continue;
        }

        let concurrent_sync_during_pull = !latest_drive.start_page_token.is_empty()
            && latest_drive.start_page_token != initial_db_token;

        if concurrent_sync_during_pull || changed_during_1b {
            let outcome = commit_concurrent_window_locked(
                coord,
                latest_drive,
                nodes,
                ConcurrentWindowCommitParams {
                    job_id: &job_id,
                    t0,
                    token_before: &token_before,
                    changed_during_1b,
                    window_fetch_res,
                },
            )
            .await?;
            return Ok(Some(outcome));
        }

        let base_commit_token = token_before;
        let progress_msg = format!("正在写入 SQLite ({} 节点) 与补齐窗口变更...", nodes.len());
        let mut latest_drive = latest_drive;
        latest_drive.start_page_token = base_commit_token.clone();
        replace_drive_tree_and_checkpoint(
            coord,
            &job_id,
            progress_msg,
            latest_drive.clone(),
            nodes,
        )
        .await?;

        let outcome = commit_tree_pull_window_locked(
            coord,
            latest_drive,
            t0,
            base_commit_token,
            defer_window_token,
            window_fetch_res,
        )
        .await?;
        return Ok(Some(outcome));
    }
}
