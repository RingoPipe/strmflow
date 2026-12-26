use crate::engine::SyncCoordinator;
use crate::gdrive::DriveChangeEntry;
use crate::job_control::JobControl;
use crate::models::*;
use anyhow::{anyhow, Result};

pub(super) fn log_tree_pull_cancelled(coord: &SyncCoordinator, drive_name: &str) {
    coord.emit_log(
        "WARN",
        "TreeSync",
        format!(
            "网盘 '{}' 全量拉取已手动停止，原有目录树与游标保持不变",
            drive_name
        ),
    );
}

pub(super) async fn load_drive_and_account(
    coord: &SyncCoordinator,
    drive_id: &str,
) -> Result<(DriveRecord, Option<GoogleAccount>)> {
    let drive_id_owned = drive_id.to_string();
    coord
        .db
        .run_blocking(move |db| {
            let drive = db
                .get_drive(&drive_id_owned)?
                .ok_or_else(|| anyhow!("网盘 '{}' 不存在", drive_id_owned))?;
            if drive.provider_type == CloudProviderType::GoogleDrive {
                let acc = db
                    .get_account(&drive.account_id)?
                    .ok_or_else(|| anyhow!("Google 账号 '{}' 不存在", drive.account_id))?;
                Ok((drive, Some(acc)))
            } else {
                Ok((drive, None))
            }
        })
        .await
}

pub(super) async fn load_drive_and_watch_account(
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

pub(super) async fn fetch_window_changes_cancellable(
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

pub(super) async fn replace_drive_tree_and_checkpoint(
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
