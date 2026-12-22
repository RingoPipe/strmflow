use super::helpers::replace_drive_tree_and_checkpoint;
use crate::engine::tree_pull::{
    window_changes::{apply_window_changes_to_db, stage_window_changes},
    TreeRebuildOutcome,
};
use crate::engine::SyncCoordinator;
use crate::gdrive::DriveChangeEntry;
use crate::integrations::RcloneRefreshHint;
use crate::models::*;
use anyhow::{anyhow, bail, Result};
use std::time::Instant;

pub(super) struct ConcurrentWindowCommitParams<'a> {
    pub(super) job_id: &'a str,
    pub(super) t0: Instant,
    pub(super) token_before: &'a str,
    pub(super) changed_during_1b: bool,
    pub(super) window_fetch_res: Result<(String, Vec<DriveChangeEntry>)>,
}

/// Data-integrity invariant: never commit `replace_drive_tree(nodes @ token_before)` with
/// `start_page_token = T_adv > token_before` unless `[token_before -> T_win >= T_adv]` is
/// atomically applied into `gd_nodes` under THIS same `drive_locks` section.
pub(super) async fn commit_concurrent_window_locked(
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
pub(in crate::engine::tree_pull) async fn commit_tree_pull_window_locked(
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
                .run_blocking(move |db| stage_window_changes(&db, preview_input))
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
                    apply_window_changes_to_db(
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
