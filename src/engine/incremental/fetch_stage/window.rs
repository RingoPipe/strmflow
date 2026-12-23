use super::changes::fetch_changes_cancellable;
use super::context::load_drive_and_watch_accounts;
use crate::engine::incremental::{
    downstream, resolve_pass, IncrementalRunCtx, IncrementalWindowOutcome, Pass3ResolvedBatch,
    StagedIncrementalWindow,
};
use crate::engine::locks::lock_mutex_cancellable;
use crate::engine::SyncCoordinator;
use anyhow::Result;

async fn handle_empty_incremental_window(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    lock: &tokio::sync::Mutex<()>,
    drive_name: &str,
    base_token: &str,
    new_token: &str,
) -> Result<IncrementalWindowOutcome> {
    if !ctx.dry_run && new_token != base_token {
        let _drive_guard = lock_mutex_cancellable(lock, ctx.ctrl_ref()).await?;
        if !advance_empty_incremental_token_cas(coord, ctx.drive_id, base_token, new_token).await? {
            return Ok(IncrementalWindowOutcome::Retry);
        }
    }
    coord.emit_log(
        "INFO",
        ctx.trigger_source,
        format!("网盘 '{}' 无新增变更 (Token={})", drive_name, new_token),
    );
    Ok(IncrementalWindowOutcome::Done(Vec::new()))
}

async fn advance_empty_incremental_token_cas(
    coord: &SyncCoordinator,
    drive_id: &str,
    base_token: &str,
    new_token: &str,
) -> Result<bool> {
    let cur_token = coord
        .db
        .get_drive(drive_id)
        .await?
        .map(|d| d.start_page_token)
        .unwrap_or_default();
    if cur_token != base_token {
        return Ok(false);
    }
    coord
        .db
        .refresh_drive_stats_and_token(drive_id, new_token)
        .await?;
    Ok(true)
}

fn log_pass3_resolution_summary(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    drive_name: &str,
    counts: (usize, usize),
    pass3: &Pass3ResolvedBatch,
    tokens: (&str, &str),
) {
    let (raw_len, coalesced_len) = counts;
    let (base_token, new_token) = tokens;
    coord.emit_log(
        "DEBUG",
        ctx.trigger_source,
        format!(
            "网盘 '{}' 增量解析完成：原始 {} -> 合并 {} -> 生效 {}（孤立 {}，游标 {} -> {}）",
            drive_name,
            raw_len,
            coalesced_len,
            pass3.resolved_changes.len(),
            pass3.orphan_alive_count,
            base_token,
            new_token
        ),
    );
    if pass3.orphan_alive_count > 0 && !ctx.dry_run {
        coord.emit_log(
            "WARN",
            "TreeHealth",
            format!(
                "网盘 '{}' 增量更新在父链回查后仍有 {} 个无法解析的孤儿节点，已暂缓推进 start_page_token 防永久漏同步，建议执行一次「全量拉取目录树」校准",
                drive_name, pass3.orphan_alive_count
            ),
        );
    }
}

pub(in crate::engine::incremental) async fn fetch_and_stage_incremental_window(
    coord: &SyncCoordinator,
    ctx: &IncrementalRunCtx<'_>,
    lock: &tokio::sync::Mutex<()>,
) -> Result<IncrementalWindowOutcome> {
    let ctrl = ctx.ctrl_ref();
    let (drive, acc, watch_acc) = {
        let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
        load_drive_and_watch_accounts(coord, ctx.drive_id).await?
    };
    let base_token = drive.start_page_token.clone();

    let (new_token, raw_changes) =
        match fetch_changes_cancellable(coord, &drive, &watch_acc, &base_token, ctx).await {
            Ok(pair) => pair,
            Err(e) if e.to_string().contains("INCREMENTAL_BACKLOG_OVERFLOW") => {
                crate::metrics::record_sync_incremental_overflow();
                if ctx.trigger_source == "PreTreeSyncCatchup" {
                    return Err(e);
                }
                return Ok(IncrementalWindowOutcome::Overflow {
                    drive_name: drive.drive_name,
                    err: e,
                });
            }
            Err(e) => return Err(e),
        };

    if raw_changes.is_empty() {
        return handle_empty_incremental_window(
            coord,
            ctx,
            lock,
            &drive.drive_name,
            &base_token,
            &new_token,
        )
        .await;
    }

    let raw_len = raw_changes.len();
    let Some(pass1) = ({
        let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
        resolve_pass::stage_incremental_pass1(coord, ctx.drive_id, &base_token, raw_changes).await?
    }) else {
        return Ok(IncrementalWindowOutcome::Retry);
    };
    resolve_pass::report_pass1_progress(
        coord,
        &drive.drive_name,
        ctx.trigger_source,
        ctx.inc_job_id,
        raw_len,
        pass1.coalesced_len,
    );

    let (mut overlay, initial_node_ids) = resolve_pass::backfill_missing_ancestors(
        coord,
        &drive,
        &watch_acc,
        &pass1.staged_alive,
        ctx.dry_run,
        ctrl,
    )
    .await?;
    let Some(pass3) = ({
        let _drive_guard = lock_mutex_cancellable(lock, ctrl).await?;
        resolve_pass::resolve_staged_changes_pass3(
            coord,
            ctx.drive_id,
            &base_token,
            &mut overlay,
            pass1.staged_alive,
            pass1.staged_deleted,
            &initial_node_ids,
        )
        .await?
    }) else {
        return Ok(IncrementalWindowOutcome::Retry);
    };

    let defer_token_advance = pass3.orphan_alive_count > 0;
    log_pass3_resolution_summary(
        coord,
        ctx,
        &drive.drive_name,
        (raw_len, pass1.coalesced_len),
        &pass3,
        (&base_token, &new_token),
    );
    let (rclone_hints, alist_refresh_paths) =
        downstream::collect_refresh_hints(&pass3.resolved_changes);
    let Some(deferred_rclone_alist) = downstream::maybe_run_sync_rclone_barrier(
        coord,
        ctx,
        &base_token,
        &rclone_hints,
        &alist_refresh_paths,
    )
    .await?
    else {
        return Ok(IncrementalWindowOutcome::Retry);
    };

    Ok(IncrementalWindowOutcome::Ready(Box::new(
        StagedIncrementalWindow {
            drive,
            acc,
            base_token,
            new_token,
            overlay,
            resolved_changes: pass3.resolved_changes,
            defer_token_advance,
            rclone_hints,
            alist_refresh_paths,
            deferred_rclone_alist,
        },
    )))
}
