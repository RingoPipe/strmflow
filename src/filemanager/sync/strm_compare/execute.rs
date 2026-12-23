use super::context::{load_compare_context, resolve_compare_target};
use super::scan::{scan_expected_cloud_strms, scan_orphan_local_strms};
use crate::engine::SyncCoordinator;
use crate::filemanager::blocking::{
    check_blocking_fs_cancelled, run_blocking_fs_cancellable, BlockingFsTier,
};
use crate::filemanager::security::{
    collect_allowed_local_roots, path_to_display_slash,
    resolve_allowed_target_path_with_roots_for_data_dir,
};
use crate::filemanager::types::{FmCompareStrmReq, FmCompareStrmResp};
use anyhow::Result;
use std::path::Path;

pub async fn compare_cloud_vs_local_strm(
    coord: &SyncCoordinator,
    req: &FmCompareStrmReq,
) -> Result<FmCompareStrmResp> {
    let (drive, cloud_path, maybe_task, sub) = load_compare_context(coord, req).await?;
    let (local_strm_dir, strm_exts, min_bytes) =
        resolve_compare_target(coord, &drive, &cloud_path, maybe_task, req)?;

    let allowed_roots = collect_allowed_local_roots(coord).await?;
    let data_dir = coord.db.data_dir().map(Path::to_path_buf);
    run_blocking_fs_cancellable(
        coord,
        BlockingFsTier::Bulk,
        "STRM 差异对比",
        move |cancel| {
            check_blocking_fs_cancelled(&cancel, "STRM 差异对比")?;
            let local_strm_dir = resolve_allowed_target_path_with_roots_for_data_dir(
                data_dir.as_deref(),
                &local_strm_dir.to_string_lossy(),
                &allowed_roots,
            )?;
            let (expected_rel_strms, missing_local, matched_count) = scan_expected_cloud_strms(
                &local_strm_dir,
                data_dir.as_deref(),
                &allowed_roots,
                sub,
                &strm_exts,
                min_bytes,
                &cancel,
            )?;
            let orphan_local = scan_orphan_local_strms(
                &local_strm_dir,
                data_dir.as_deref(),
                &allowed_roots,
                &expected_rel_strms,
                &cancel,
            )?;
            Ok(FmCompareStrmResp {
                cloud_path,
                local_strm_dir: path_to_display_slash(&local_strm_dir),
                matched_count,
                missing_local,
                orphan_local,
            })
        },
    )
    .await
}
