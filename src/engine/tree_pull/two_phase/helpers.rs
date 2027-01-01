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
                        .unwrap_or(cur_acc)
                } else {
                    cur_acc
                };
            Ok((cur_drive_pre, watch_acc))
        })
        .await
}

pub(super) const MAX_TREE_WINDOW_CHANGE_PAGES: usize = 50;

pub(super) struct WindowFetchParams<'a> {
    pub(super) job_id: &'a str,
    pub(super) node_count: usize,
    pub(super) drive: &'a DriveRecord,
    pub(super) watch_acc: &'a GoogleAccount,
    pub(super) token_before: &'a str,
}

async fn run_cancellable<T, F>(active_ctrl: Option<&JobControl>, fut: F) -> Option<T>
where
    F: std::future::Future<Output = T>,
{
    if let Some(c) = active_ctrl {
        tokio::select! {
            biased;
            _ = c.cancelled() => None,
            res = fut => Some(res),
        }
    } else {
        Some(fut.await)
    }
}

pub(super) async fn fetch_window_changes_cancellable(
    coord: &SyncCoordinator,
    params: WindowFetchParams<'_>,
    active_ctrl: Option<&JobControl>,
) -> Option<Result<(String, Vec<DriveChangeEntry>)>> {
    coord.update_job_progress(
        params.job_id,
        "正在补齐建树窗口变更...",
        params.node_count,
        Some(params.node_count),
    );
    let gdrive_drive = coord.gdrive.drive();
    let drive_name = params.drive.drive_name.as_str();
    let job_id = params.job_id;
    let node_count = params.node_count;
    let window_fetch_fut = gdrive_drive.fetch_incremental_changes_with_progress(
        params.watch_acc,
        &params.drive.drive_id,
        params.drive.is_team_drive,
        params.token_before,
        Some(MAX_TREE_WINDOW_CHANGE_PAGES),
        |pages, count| {
            coord.update_job_progress(
                job_id,
                format!(
                    "正在补齐建树窗口变更（第 {} 页，累计 {} 条）...",
                    pages, count
                ),
                node_count,
                Some(node_count),
            );
            if (pages == 1 && count > 0) || pages.is_multiple_of(5) {
                coord.emit_log(
                    "INFO",
                    "TreeSync",
                    format!(
                        "网盘 '{}' 正在补齐建树窗口变更：第 {} 页，累计 {} 条...",
                        drive_name, pages, count
                    ),
                );
            }
        },
    );
    let res = run_cancellable(active_ctrl, window_fetch_fut).await?;
    match res {
        Err(e) if e.to_string().contains("INCREMENTAL_BACKLOG_OVERFLOW") => {
            coord.emit_log(
                "WARN",
                "TreeSync",
                format!(
                    "网盘 '{}' 建树窗口期变更超过 {} 页上限（{}，云端疑似正在批量迁移）；已停止单流回放并尝试推进至最新游标，建议待云端迁移稳定后补跑一次全量树同步",
                    drive_name, MAX_TREE_WINDOW_CHANGE_PAGES, e
                ),
            );
            let token_fut = gdrive_drive.get_start_page_token(
                params.watch_acc,
                &params.drive.drive_id,
                params.drive.is_team_drive,
            );
            let fresh_res = run_cancellable(active_ctrl, token_fut).await?;
            match fresh_res {
                Ok(fresh_token) if !fresh_token.trim().is_empty() => {
                    Some(Ok((fresh_token, Vec::new())))
                }
                _ => Some(Err(e)),
            }
        }
        other => Some(other),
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
