use crate::engine::incremental::IncrementalRunCtx;
use crate::engine::SyncCoordinator;
use crate::gdrive::DriveChangeEntry;
use crate::models::*;
use anyhow::{bail, Result};

pub(super) async fn fetch_changes_cancellable(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    watch_acc: &GoogleAccount,
    base_token: &str,
    ctx: &IncrementalRunCtx<'_>,
) -> Result<(String, Vec<DriveChangeEntry>)> {
    let fetch_fut = fetch_drive_incremental_changes(
        coord,
        drive,
        watch_acc,
        base_token,
        ctx.dry_run,
        ctx.trigger_source,
        ctx.inc_job_id,
    );
    if let Some(c) = ctx.ctrl_ref() {
        if c.is_cancelled() {
            bail!("任务已取消");
        }
        tokio::select! {
            biased;
            _ = c.cancelled() => bail!("任务已取消"),
            res = fetch_fut => res,
        }
    } else {
        fetch_fut.await
    }
}

async fn fetch_drive_incremental_changes(
    coord: &SyncCoordinator,
    drive: &DriveRecord,
    watch_acc: &GoogleAccount,
    base_token: &str,
    dry_run: bool,
    trigger_source: &str,
    inc_job_id: Option<&str>,
) -> Result<(String, Vec<DriveChangeEntry>)> {
    // Guard against massive single-threaded `changes.list` backlogs (e.g. >20,000 changes after bulk dedupe/move)
    let max_inc_pages = if !dry_run && drive.is_team_drive {
        Some(20usize)
    } else {
        None
    };
    coord
        .gdrive
        .drive()
        .fetch_incremental_changes_with_progress(
            watch_acc,
            &drive.drive_id,
            drive.is_team_drive,
            base_token,
            max_inc_pages,
            |pages, cnt| {
                report_incremental_fetch_progress(
                    coord,
                    &drive.drive_name,
                    trigger_source,
                    inc_job_id,
                    pages,
                    cnt,
                );
            },
        )
        .await
}

fn report_incremental_fetch_progress(
    coord: &SyncCoordinator,
    drive_name: &str,
    trigger_source: &str,
    inc_job_id: Option<&str>,
    pages: usize,
    cnt: usize,
) {
    if let Some(jid) = inc_job_id {
        coord.update_job_progress(
            jid,
            format!(
                "正在拉取云端增量变更：第 {} 页（累计 {} 条）...",
                pages, cnt
            ),
            cnt,
            None,
        );
    } else if pages == 3 || pages.is_multiple_of(5) {
        coord.emit_log(
            "INFO",
            trigger_source,
            format!(
                "网盘 '{}' 正在追平大量云端变更：已拉取第 {} 页（累计 {} 条）...",
                drive_name, pages, cnt
            ),
        );
    }
}
