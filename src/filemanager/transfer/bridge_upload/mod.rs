mod execute;
mod plan;
mod reconcile;

#[cfg(test)]
#[allow(clippy::too_many_lines)]
mod tests;

use super::super::types::{FmOpResult, FmTransferReq};
use super::super::{
    notify_rclone_paths, resolve_cloud_folder_in_drive, resolve_drive_writable_pool_or_err,
};
use crate::engine::SyncCoordinator;
use anyhow::{anyhow, Result};

pub(super) async fn transfer_local_to_cloud(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    is_move: bool,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let dst_drive_id_q = req.dst_drive_id.trim().to_string();
    let dst_folder_id_q = req.dst_folder_id.clone();
    let (dst_drive, dst_acc, dst_fid) = coord
        .db
        .run_blocking(move |db| {
            let dst_drive = db
                .get_drive(&dst_drive_id_q)?
                .ok_or_else(|| anyhow!("目标网盘不存在"))?;
            let dst_acc = db
                .get_account(&dst_drive.account_id)?
                .ok_or_else(|| anyhow!("未找到目标网盘账号"))?;
            let dst_fid =
                resolve_cloud_folder_in_drive(&db, &dst_folder_id_q, &dst_drive.drive_id)?;
            Ok((dst_drive, dst_acc, dst_fid))
        })
        .await?;
    let pool =
        resolve_drive_writable_pool_or_err(coord, &dst_drive, &dst_acc, false, "上传文件").await?;

    let (upload_jobs, plan_failed, plan_errors) =
        plan::plan_local_upload_jobs(coord, &req.item_ids).await?;
    out.failed += plan_failed;
    out.errors.extend(plan_errors);

    let hints =
        execute::execute_local_upload_jobs(coord, pool, &dst_fid, is_move, upload_jobs, &mut out)
            .await?;

    notify_rclone_paths(coord, hints).await;
    Ok(out)
}
