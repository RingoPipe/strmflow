mod execute;
mod load;
mod plan;

pub(super) use super::bridge_upload::transfer_local_to_cloud;
#[cfg(test)]
pub(super) use execute::effective_download_streams;

use super::super::types::{FmOpResult, FmTransferReq};
use crate::engine::SyncCoordinator;
use anyhow::Result;

pub(super) async fn transfer_cloud_to_local(
    coord: &SyncCoordinator,
    req: &FmTransferReq,
    mut out: FmOpResult,
) -> Result<FmOpResult> {
    let (src_drive, src_acc, fetched_items, missing_count) =
        load::load_cloud_download_items(coord, &req.src_drive_id, &req.item_ids).await?;
    let (read_accts, _, _, _, _) = coord.resolve_drive_read_pool(&src_drive, &src_acc).await;
    let read_n = read_accts.len().max(1);
    let read_p = crate::gdrive::count_distinct_projects(&read_accts);
    let base_dl_streams = crate::gdrive::auto_meta_download_streams(read_n, read_p, 0);

    let mut plan =
        plan::plan_cloud_download_jobs(coord, req.dst_path.clone(), fetched_items, missing_count)
            .await?;
    out.failed += plan.plan_failed;
    out.errors.extend(plan.plan_errors);

    execute::execute_cloud_download_jobs(
        coord,
        &src_drive,
        &src_acc,
        base_dl_streams,
        plan.jobs,
        &mut plan.dir_summaries,
        &mut out,
    )
    .await?;

    for summary in plan.dir_summaries {
        if summary.failed == 0 {
            out.succeeded += 1;
            out.messages.push(format!(
                "已下载目录 {} ({} 文件)",
                summary.name, summary.succeeded
            ));
        }
    }
    Ok(out)
}
