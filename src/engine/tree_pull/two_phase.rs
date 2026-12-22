use super::super::locks::{lock_mutex_cancellable, lock_mutex_owned_cancellable};
use super::super::SyncCoordinator;
use super::{fetch, TreeRebuildOutcome};
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use std::time::Instant;

/// Two-phase lockless full-tree pull.
/// Caller MUST NOT hold `coord.lock_for_drive(drive_id)`.
/// First fetches Google Drive listing pages without holding `drive_locks`, then fetches
/// `[token_before -> T_win]` window changes without holding `drive_locks` BEFORE mutating
/// SQLite (so concurrent incremental syncs never observe a half-replaced tree), and finally
/// acquires `drive_locks` ONCE (zero network I/O) to atomically commit `replace_drive_tree`
/// and stage/commit window changes without ever regressing `start_page_token` backwards.
pub(super) async fn pull_drive_full_tree_two_phase_with_control(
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

    let t0 = Instant::now();
    let Some((token_before, nodes, job_id, _owned_guard)) =
        fetch::fetch_drive_tree_pages_controlled(
            coord,
            &drive,
            &acc,
            existing_job_id,
            continue_calibrate,
            parent_ctrl,
        )
        .await?
    else {
        return Ok(None);
    };

    let lock = coord.lock_for_drive(drive_id);
    const MAX_WINDOW_ATTEMPTS: usize = 3;
    for attempt in 0..MAX_WINDOW_ATTEMPTS {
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
            &cur_drive_pre,
            &watch_acc,
            &token_before,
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
    unreachable!("pull_drive_full_tree_two_phase retry loop always returns on final attempt")
}

struct ConcurrentWindowCommitParams<'a> {
    job_id: &'a str,
    t0: Instant,
    token_before: &'a str,
    changed_during_1b: bool,
    window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
}

fn log_tree_pull_cancelled(coord: &SyncCoordinator, drive_name: &str) {
    coord.emit_log(
        "WARN",
        "TreeSync",
        format!(
            "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
            drive_name
        ),
    );
}

async fn load_drive_and_account(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, GoogleAccount)> {
    let drive_id_owned = drive_id.to_string();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_owned)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_owned))?;
            let acc = db
                .get_account(&drive.account_id)?
                .ok_or_else(|| anyhow!("Google 账号 '{}' 不存在", drive.account_id))?;
            Ok((drive, acc))
        })
        .await
}

async fn load_drive_and_watch_account(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, GoogleAccount)> {
    let drive_id_pre = drive_id.to_string();
    coord
        .db
        .run_blocking(move |db| {
            let cur_drive_pre = db
                .get_drive(&drive_id_pre)?
                .ok_or_else(|| anyhow!("全量拉取期间网盘 '{}' 已被删除", drive_id_pre))?;
            let cur_acc = db
                .get_account(&cur_drive_pre.account_id)?
                .ok_or_else(|| anyhow!("Google 账号 '{}' 不存在", cur_drive_pre.account_id))?;
            let watch_acc =
                if cur_drive_pre.effective_watch_account_id() != cur_drive_pre.account_id {
                    db.get_account(cur_drive_pre.effective_watch_account_id())?
                        .unwrap_or_else(|| cur_acc.clone())
                } else {
                    cur_acc.clone()
                };
            Ok((cur_drive_pre, watch_acc))
        })
        .await
}

async fn fetch_window_changes_cancellable(
    coord: &SyncCoordinator,
    cur_drive_pre: &DriveRecord,
    watch_acc: &GoogleAccount,
    token_before: &str,
    active_ctrl: Option<&JobControl>,
) -> Option<Result<(String, Vec<DriveChangeEntry>)>> {
    let gdrive_drive = coord.gdrive.drive();
    let window_fetch_fut = gdrive_drive.fetch_incremental_changes(
        watch_acc,
        &cur_drive_pre.drive_id,
        cur_drive_pre.is_team_drive,
        token_before,
    );
    if let Some(c) = active_ctrl {
        tokio::select! {
            biased;
            _ = c.cancelled() => None,
            res = window_fetch_fut => Some(res),
        }
    } else {
        Some(window_fetch_fut.await)
    }
}

async fn replace_drive_tree_and_checkpoint(
    coord: &SyncCoordinator,
    job_id: &str,
    progress_msg: String,
    drive_for_write: DriveRecord,
    nodes: Vec<CloudNode>,
) -> Result<()> {
    coord.update_job_progress(job_id, progress_msg, nodes.len(), Some(nodes.len()));
    coord
        .db
        .run_blocking_write(move |db| db.replace_drive_tree(&drive_for_write, &nodes))
        .await?;
    coord
        .db
        .checkpoint_wal_best_effort("replace_drive_tree", crate::db::BULK_WAL_CHECKPOINT_TIMEOUT)
        .await;
    Ok(())
}

/// Data-integrity invariant: never commit `replace_drive_tree(nodes @ token_before)` with
/// `start_page_token = T_adv > token_before` unless `[token_before -> T_win >= T_adv]` is
/// atomically applied into `gd_nodes` under THIS same `drive_locks` section.
async fn commit_concurrent_window_locked(
    coord: &SyncCoordinator,
    mut latest_drive: DriveRecord,
    nodes: Vec<CloudNode>,
    params: ConcurrentWindowCommitParams<'_>,
) -> Result<TreeRebuildOutcome> {
    if params.changed_during_1b {
        let msg = format!(
            "网盘 '{}' 并发增量同步在窗口拉取期间持续推进游标 (Token={})，为防止目录树丢失窗口变更已中止本次覆盖，原有目录树与游标保持不变",
            latest_drive.drive_name, latest_drive.start_page_token
        );
        coord.emit_log("WARN", "TreeSync", &msg);
        bail!("{}", msg);
    }
    let (win_token, raw_window_changes) = match params.window_fetch_res {
        Ok(pair) => pair,
        Err(e) => {
            let msg = format!(
                "网盘 '{}' 并发增量同步已推进游标至 {}，但建树窗口变更补齐失败 ({})；为防止目录树丢失变更已中止本次覆盖，原有目录树与游标保持不变",
                latest_drive.drive_name, latest_drive.start_page_token, e
            );
            coord.emit_log("WARN", "TreeSync", &msg);
            bail!("{}", msg);
        }
    };

    let base_commit_token = latest_drive.start_page_token.clone();
    let safe_win_token = if win_token.is_empty() || win_token == params.token_before {
        base_commit_token.clone()
    } else {
        win_token
    };

    let progress_msg = format!(
        "正在写入 SQLite ({} 节点) 与原子补齐窗口变更...",
        nodes.len()
    );
    latest_drive.start_page_token = base_commit_token.clone();
    replace_drive_tree_and_checkpoint(
        coord,
        params.job_id,
        progress_msg,
        latest_drive.clone(),
        nodes,
    )
    .await?;

    let mut outcome = commit_tree_pull_window_locked(
        coord,
        latest_drive,
        params.t0,
        base_commit_token,
        false,
        Ok((safe_win_token, raw_window_changes)),
    )
    .await?;
    outcome.needs_reconcile = true;
    outcome.has_unresolved_delete = true;
    Ok(outcome)
}

struct WindowCommitState {
    window_change_count: usize,
    rclone_hints: Vec<RcloneRefreshHint>,
    changed_paths: Vec<String>,
    has_unresolved_delete: bool,
    pending_window_token: Option<String>,
    deferred_window_changes: Vec<DriveChangeEntry>,
}

/// Caller MUST hold `coord.lock_for_drive(&drive.drive_id)`.
/// Verifies `start_page_token == token_before` (CAS) before staging or committing window changes
/// fetched outside `drive_locks`, preventing stale window catch-up from regressing a cursor
/// already advanced by a concurrent sync.
pub(super) async fn commit_tree_pull_window_locked(
    coord: &SyncCoordinator,
    drive: DriveRecord,
    t0: Instant,
    token_before: String,
    defer_window_token: bool,
    window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
) -> Result<TreeRebuildOutcome> {
    let cur_drive = coord
        .db
        .get_drive(&drive.drive_id)
        .await?
        .ok_or_else(|| anyhow!("增量追赶期间网盘 '{}' 已被删除", drive.drive_id))?;

    let state = if cur_drive.start_page_token != token_before {
        coord.emit_log(
            "INFO",
            "TreeSync",
            format!(
                "网盘 '{}' 建树窗口期游标已被并发同步推进 ({} -> {})，跳过重复窗口提交",
                cur_drive.drive_name, token_before, cur_drive.start_page_token
            ),
        );
        WindowCommitState {
            window_change_count: 0,
            rclone_hints: Vec::new(),
            changed_paths: Vec::new(),
            has_unresolved_delete: false,
            pending_window_token: None,
            deferred_window_changes: Vec::new(),
        }
    } else {
        apply_or_stage_window_fetch_result(
            coord,
            &drive,
            &token_before,
            defer_window_token,
            window_fetch_res,
        )
        .await?
    };

    let updated = coord
        .db
        .get_drive(&drive.drive_id)
        .await?
        .ok_or_else(|| anyhow!("保存后未找到网盘记录"))?;

    coord.emit_log(
        "SUCCESS",
        "TreeSync",
        format!(
            "网盘 '{}' 目录树更新完成：{} 节点，窗口期并发变更 {} 条，耗时 {:.2}s，Token={}",
            updated.drive_name,
            updated.total_nodes,
            state.window_change_count,
            t0.elapsed().as_secs_f64(),
            updated.start_page_token
        ),
    );

    Ok(TreeRebuildOutcome {
        drive: updated,
        token_before,
        window_change_count: state.window_change_count,
        needs_reconcile: false,
        rclone_hints: state.rclone_hints,
        changed_paths: state.changed_paths,
        has_unresolved_delete: state.has_unresolved_delete,
        pending_window_token: state.pending_window_token,
        deferred_window_changes: state.deferred_window_changes,
    })
}

async fn apply_or_stage_window_fetch_result(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    token_before: &str,
    defer_window_token: bool,
    window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
) -> Result<WindowCommitState> {
    let mut state = WindowCommitState {
        window_change_count: 0,
        rclone_hints: Vec::new(),
        changed_paths: Vec::new(),
        has_unresolved_delete: false,
        pending_window_token: None,
        deferred_window_changes: Vec::new(),
    };
    let (new_token, raw_window_changes) = match window_fetch_res {
        Ok(pair) => pair,
        Err(e) => {
            coord.emit_log(
                "WARN",
                "TreeSync",
                format!(
                    "网盘 '{}' 建树后置游标补齐暂未成功（将在下轮增量同步追平）: {}",
                    drive.drive_name, e
                ),
            );
            return Ok(state);
        }
    };

    if !raw_window_changes.is_empty() {
        let coalesced = SyncCoordinator::coalesce_raw_changes(raw_window_changes);
        state.window_change_count = coalesced.len();
        if defer_window_token {
            let preview_input = coalesced.clone();
            let (_overlay, hints, paths, unresolved_del) = coord
                .db
                .run_blocking(move |db| super::stage_window_changes(&db, preview_input))
                .await?;
            state.rclone_hints = hints;
            state.changed_paths = paths;
            state.has_unresolved_delete = unresolved_del;
            state.deferred_window_changes = coalesced;
            if !new_token.is_empty() && new_token != token_before {
                state.pending_window_token = Some(new_token);
            }
        } else {
            let token_to_commit_owned =
                (!new_token.is_empty() && new_token != token_before).then(|| new_token.clone());
            let drive_id_owned = drive.drive_id.clone();
            let (hints, paths, unresolved_del) = coord
                .db
                .run_blocking_write(move |db| {
                    super::apply_window_changes_to_db(
                        &db,
                        &drive_id_owned,
                        coalesced,
                        token_to_commit_owned.as_deref(),
                    )
                })
                .await?;
            state.rclone_hints = hints;
            state.changed_paths = paths;
            state.has_unresolved_delete = unresolved_del;
        }
    } else if !new_token.is_empty() && new_token != token_before {
        if defer_window_token {
            state.pending_window_token = Some(new_token);
        } else {
            coord
                .db
                .refresh_drive_stats_and_token(&drive.drive_id, &new_token)
                .await?;
        }
    }
    Ok(state)
}
